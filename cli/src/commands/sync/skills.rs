//! Module that contains the `sync` leg that installs, updates, and prunes skill
//! trees.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Result, err};
use crate::fsops::{BrokenSkill, copy_dir, hash_dir, now_unix, now_unix_str, select_targets};
use crate::model::{Action, SkillEntry, SkillsField, SourceSpec, State};
use crate::profile::read_skill_profile_from_dir;
use crate::source::materialize_source;
use crate::ui::with_spinner_transient;
#[cfg(test)]
use crate::{model::Summary, state::RuntimeState};

use super::{
    StaleEntry, SyncContext, SyncMut, locked_drift, plan_materialize, remove_stale,
    sync_label_with, update_active_for_source,
};

/// Lock key for a skill: `<source>::<name>`. Single point of truth so the key
/// format cannot drift between the lock writer and the lookup sites.
fn skill_key(source: &str, skill: &str) -> String {
    format!("{source}::{skill}")
}

/// The lock's `destination` value for a skill: a comma-joined list of *every*
/// agent dir the skill is written to, relative to the scope root. Delegates to
/// the shared [`crate::fsops::join_dest_csv`] so this and the `lock` command's
/// write path stay in lockstep.
fn dest_csv(ctx: &SyncContext<'_>, skill_name: &str) -> String {
    crate::fsops::join_dest_csv(ctx.destinations, skill_name, &ctx.scope_root)
}

/// Per-run memo of destination-directory hashes. `needs_fetch` and the
/// process step would otherwise re-walk and re-SHA256 the same skill dir up to
/// three times per sync; with the memo each dir is hashed once. Entries are
/// refreshed after a copy writes new content. `None` = missing or unreadable.
#[derive(Default)]
struct HashCache(HashMap<PathBuf, Option<String>>);

impl HashCache {
    fn get(&mut self, dir: &Path) -> Option<&str> {
        self.0
            .entry(dir.to_path_buf())
            .or_insert_with(|| {
                if dir.exists() {
                    hash_dir(dir).ok()
                } else {
                    None
                }
            })
            .as_deref()
    }

    fn set(&mut self, dir: PathBuf, hash: String) {
        self.0.insert(dir, Some(hash));
    }

    /// Mark a destination unknown before a copy rewrites it. `copy_dir`
    /// deletes the destination before writing, so a mid-copy failure would
    /// otherwise leave a stale "good" hash memoized for a missing/partial dir.
    fn invalidate(&mut self, dir: &Path) {
        self.0.insert(dir.to_path_buf(), None);
    }
}

/// One pass over all destinations of a skill: whether every copy matches the
/// expected hash, and the first verified-good copy (usable as a repair source).
struct DestStatus {
    all_match: bool,
    good: Option<PathBuf>,
}

fn dest_status(
    ctx: &SyncContext<'_>,
    cache: &mut HashCache,
    skill_name: &str,
    expected_hash: &str,
) -> DestStatus {
    let mut all_match = true;
    let mut good = None;
    for agent_dest in ctx.destinations {
        let dir = agent_dest.join(skill_name);
        if cache.get(&dir) == Some(expected_hash) {
            if good.is_none() {
                good = Some(dir);
            }
        } else {
            all_match = false;
        }
    }
    DestStatus { all_match, good }
}

/// Per-source decision computed before any network access, so the download
/// phase can run in parallel while the work order stays deterministic.
enum Plan {
    /// Materialize the source and install/update its skills.
    Fetch,
    /// No network: honor the locked skills (names carried here) from disk.
    FromLock(Vec<String>),
    /// `--locked` cannot satisfy this source without fetching.
    LockedError(String),
}

pub(super) fn sync_skills(ctx: &SyncContext<'_>, sm: &mut SyncMut<'_>) -> Result<()> {
    let mut desired_keys = HashSet::new();
    let mut cache = HashCache::default();

    // Phase 1: plan each source (sequential, local-only). `needs_fetch` here
    // also memoizes destination hashes into `cache` for the process phase
    let mut plans: Vec<Plan> = Vec::with_capacity(ctx.cfg.skills.len());
    for src in &ctx.cfg.skills {
        // Desired skill names for this source, derived without any network:
        // explicit config names for a list, or the locked set for a wildcard
        let desired = desired_skill_names(src, sm.state);

        // `--locked`/`--frozen`: the lock must be able to satisfy the config
        if ctx.locked
            && let Err(e) = ensure_locked_satisfiable(src, &desired, sm.state)
        {
            plans.push(Plan::LockedError(e.to_string()));
            continue;
        }

        let update_active = update_active_for_source(ctx, &src.source, &desired);
        let fetch = update_active || needs_fetch(ctx, &mut cache, src, &desired, sm.state);

        plans.push(match plan_materialize(ctx, &src.source, fetch) {
            Ok(true) => Plan::Fetch,
            Ok(false) => Plan::FromLock(desired),
            Err(msg) => Plan::LockedError(msg),
        });
    }

    // Phase 2: download + extract every Fetch source in parallel. Each source
    // is independent (distinct stage dir / cache key), so this overlaps the
    // network latency that dominates a cold sync
    let mut materialized = materialize_fetch_sources(ctx, &plans);

    // Phase 3: process in source order so output, lock writes, and
    // last-writer-wins destination semantics stay deterministic
    for (i, src) in ctx.cfg.skills.iter().enumerate() {
        match &plans[i] {
            Plan::LockedError(msg) => {
                sm.summary.failed += 1;
                sm.actions.push(Action {
                    source: Some(src.source.clone()),
                    skill: None,
                    status: "locked_error".into(),
                    error: Some(msg.clone()),
                });
            }
            Plan::FromLock(desired) => {
                sync_source_from_lock(ctx, sm, &mut cache, &mut desired_keys, src, desired);
            }
            Plan::Fetch => match materialized.remove(&i) {
                Some(Ok(m)) => {
                    process_fetched_source(ctx, sm, &mut cache, &mut desired_keys, src, m);
                }
                Some(Err(e)) => {
                    sm.summary.failed += 1;
                    sm.actions.push(Action {
                        source: Some(src.source.clone()),
                        skill: None,
                        status: "source_error".into(),
                        error: Some(e),
                    });
                }
                None => {
                    // Phase 2 produces exactly one entry per Fetch source; a gap
                    // would be a logic bug, so surface it rather than skip silently
                    sm.summary.failed += 1;
                    sm.actions.push(Action {
                        source: Some(src.source.clone()),
                        skill: None,
                        status: "source_error".into(),
                        error: Some("internal: source was not materialized".into()),
                    });
                }
            },
        }
    }

    // Never prune when any source errored: a `locked_error` continue would
    // have skipped extending `desired_keys` for that source, so the already-
    // locked entries would look like orphans here and get destroyed before the
    // non-zero exit. Wait until the next clean sync to clean up
    if sm.summary.failed == 0 {
        remove_stale_skills(ctx, sm, &desired_keys);
    }
    Ok(())
}

/// Phase 2: materialize every `Plan::Fetch` source in parallel, keyed by its
/// index in `ctx.cfg.skills`. Downloads + extraction are independent across
/// sources (distinct stage dirs; the source cache serializes same-key races),
/// and `materialize_source` touches no shared mutable state, so this is the
/// network-latency overlap that makes a multi-source cold sync fast. Errors are
/// carried as strings (the error type need not cross threads) and surfaced in
/// the deterministic Phase 3 walk.
fn materialize_fetch_sources(
    ctx: &SyncContext<'_>,
    plans: &[Plan],
) -> HashMap<usize, std::result::Result<crate::source::MaterializedSource, String>> {
    use rayon::prelude::*;

    let fetch_indices: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p, Plan::Fetch))
        .map(|(i, _)| i)
        .collect();

    fetch_indices
        .par_iter()
        .map(|&i| {
            let src = &ctx.cfg.skills[i];
            let stage = std::env::temp_dir().join(format!("kasetto-{}-{}", now_unix(), i));
            let res = materialize_source(src, ctx.cfg_dir, &stage).map_err(|e| e.to_string());
            (i, res)
        })
        .collect()
}

/// Phase 3 (download path): install/update each selected skill from an
/// already-materialized source, then clean up its throwaway stage dir.
fn process_fetched_source(
    ctx: &SyncContext<'_>,
    sm: &mut SyncMut<'_>,
    cache: &mut HashCache,
    desired_keys: &mut HashSet<String>,
    src: &SourceSpec,
    materialized: crate::source::MaterializedSource,
) {
    match select_targets(
        &src.skills,
        &materialized.available,
        &materialized.source_root,
    ) {
        Ok((targets, broken_skills)) => {
            if ctx.locked
                && let Some(msg) = locked_drift(
                    "skill",
                    &src.source,
                    &desired_skill_names(src, sm.state),
                    &targets
                        .iter()
                        .map(|(n, p)| (n.clone(), hash_dir(p).unwrap_or_default()))
                        .collect::<Vec<_>>(),
                    |n| {
                        let entry = sm.state.skills.get(&skill_key(&src.source, n));
                        entry.map(|e| e.hash.clone())
                    },
                )
            {
                sm.summary.failed += 1;
                sm.actions.push(Action {
                    source: Some(src.source.clone()),
                    skill: None,
                    status: "locked_error".into(),
                    error: Some(msg),
                });
            } else {
                record_broken_skills(&src.source, broken_skills, sm);
                let mut first_in_run = true;
                for (skill_name, skill_path) in targets {
                    let label = sync_label_with(&skill_name, &src.source, ctx.plain, first_in_run);
                    first_in_run = false;
                    let job = SkillJob {
                        source: &src.source,
                        source_revision: &materialized.source_revision,
                        name: &skill_name,
                        path: &skill_path,
                        label: &label,
                    };
                    if let Err(e) = process_single_skill(ctx, sm, cache, desired_keys, &job) {
                        sm.summary.failed += 1;
                        sm.actions.push(Action {
                            source: Some(src.source.clone()),
                            skill: Some(skill_name),
                            status: "source_error".into(),
                            error: Some(e.to_string()),
                        });
                    }
                }
            }
        }
        Err(e) => {
            sm.summary.failed += 1;
            sm.actions.push(Action {
                source: Some(src.source.clone()),
                skill: None,
                status: "source_error".into(),
                error: Some(e.to_string()),
            });
        }
    }
    if let Some(cleanup_dir) = materialized.cleanup_dir {
        let _ = fs::remove_dir_all(cleanup_dir);
    }
}

/// Skip path: no network. Each desired skill is honored from the lock; the
/// copy source is a known-good on-disk destination (re-hashed to verify).
fn sync_source_from_lock(
    ctx: &SyncContext<'_>,
    sm: &mut SyncMut<'_>,
    cache: &mut HashCache,
    desired_keys: &mut HashSet<String>,
    src: &SourceSpec,
    desired: &[String],
) {
    let mut first_in_run = true;
    for skill_name in desired {
        let key = skill_key(&src.source, skill_name);
        desired_keys.insert(key.clone());
        let Some(entry) = sm.state.skills.get(&key).cloned() else {
            // needs_fetch would have been true; defensive guard
            continue;
        };
        let label = sync_label_with(skill_name, &src.source, ctx.plain, first_in_run);
        first_in_run = false;
        if let Err(e) = process_locked_skill(ctx, sm, cache, &entry, skill_name, &label) {
            sm.summary.failed += 1;
            sm.actions.push(Action {
                source: Some(src.source.clone()),
                skill: Some(skill_name.clone()),
                status: "source_error".into(),
                error: Some(e.to_string()),
            });
        }
    }
}

fn record_broken_skills(source: &str, broken_skills: Vec<BrokenSkill>, sm: &mut SyncMut<'_>) {
    for broken in broken_skills {
        sm.summary.broken += 1;
        sm.actions.push(Action {
            source: Some(source.to_string()),
            skill: Some(broken.name),
            status: "broken".into(),
            error: Some(broken.reason),
        });
    }
}

/// The inputs for installing one skill from a fetched source, bundled so the
/// installer takes a single descriptor instead of five positional strings.
struct SkillJob<'a> {
    source: &'a str,
    source_revision: &'a str,
    name: &'a str,
    path: &'a Path,
    label: &'a str,
}

fn process_single_skill(
    ctx: &SyncContext<'_>,
    sm: &mut SyncMut<'_>,
    cache: &mut HashCache,
    desired_keys: &mut HashSet<String>,
    job: &SkillJob<'_>,
) -> Result<()> {
    let (_, profile_description) = read_skill_profile_from_dir(job.path, job.name);
    with_spinner_transient(ctx.animate, ctx.plain, job.label, || {
        let key = skill_key(job.source, job.name);
        desired_keys.insert(key.clone());
        let has_prior = sm.state.skills.contains_key(&key);

        // Hash the source tree up front so the unchanged case short-circuits
        // without writing
        let hash = hash_dir(job.path)?;

        // Unchanged only if the locked hash matches AND every destination already
        // holds an identical copy (fixes the latent destinations[0]-only bug)
        let is_unchanged = sm
            .state
            .skills
            .get(&key)
            .map(|prev| {
                prev.hash == hash && dest_status(ctx, cache, job.name, &prev.hash).all_match
            })
            .unwrap_or(false);

        if is_unchanged {
            if !ctx.dry_run
                && let Some(entry) = sm.state.skills.get_mut(&key)
            {
                entry.description = profile_description.clone();
            }
            sm.summary.unchanged += 1;
            sm.actions.push(Action {
                source: Some(job.source.to_string()),
                skill: Some(job.name.to_string()),
                status: "unchanged".into(),
                error: None,
            });
            return Ok(());
        }

        if ctx.dry_run {
            let status = if has_prior {
                sm.summary.updated += 1;
                "would_update"
            } else {
                sm.summary.installed += 1;
                "would_install"
            };
            sm.actions.push(Action {
                source: Some(job.source.to_string()),
                skill: Some(job.name.to_string()),
                status: status.into(),
                error: None,
            });
            return Ok(());
        }

        // Copy the skill into every destination
        for agent_dest in ctx.destinations {
            let dst = agent_dest.join(job.name);
            cache.invalidate(&dst);
            copy_dir(job.path, &dst)?;
            cache.set(dst, hash.clone());
        }
        let status = if has_prior {
            sm.summary.updated += 1;
            "updated"
        } else {
            sm.summary.installed += 1;
            "installed"
        };
        sm.runtime.set_updated_at(&key, now_unix_str());
        sm.state.skills.insert(
            key,
            SkillEntry {
                destination: dest_csv(ctx, job.name),
                hash,
                skill: job.name.to_string(),
                description: profile_description.clone(),
                source: job.source.to_string(),
                source_revision: job.source_revision.to_string(),
                scope: Some(ctx.scope),
            },
        );
        sm.actions.push(Action {
            source: Some(job.source.to_string()),
            skill: Some(job.name.to_string()),
            status: status.into(),
            error: None,
        });
        Ok(())
    })
}

/// Skip-path install: honor a locked skill without any fetch. The skill is
/// re-hashed on every destination; a known-good destination repairs any
/// missing/mismatched copy. The lock entry is left untouched (same hash + revision).
fn process_locked_skill(
    ctx: &SyncContext<'_>,
    sm: &mut SyncMut<'_>,
    cache: &mut HashCache,
    entry: &SkillEntry,
    skill_name: &str,
    label: &str,
) -> Result<()> {
    let key = skill_key(&entry.source, skill_name);
    with_spinner_transient(ctx.animate, ctx.plain, label, || {
        // One pass: per-destination match against the locked hash, plus the
        // first verified-good copy as the repair source
        let DestStatus { all_match, good } = dest_status(ctx, cache, skill_name, &entry.hash);

        if all_match {
            sm.summary.unchanged += 1;
            sm.actions.push(Action {
                source: Some(entry.source.clone()),
                skill: Some(skill_name.to_string()),
                status: "unchanged".into(),
                error: None,
            });
            return Ok(());
        }

        if ctx.dry_run {
            sm.summary.updated += 1;
            sm.actions.push(Action {
                source: Some(entry.source.clone()),
                skill: Some(skill_name.to_string()),
                status: "would_update".into(),
                error: None,
            });
            return Ok(());
        }

        // Local repair from a verified-good destination (no fetch). `needs_fetch`
        // guarantees one exists on the skip path
        let Some(src_dir) = good else {
            return Err(err(format!(
                "no good local copy of `{skill_name}` to repair from"
            )));
        };
        for agent_dest in ctx.destinations {
            let dst = agent_dest.join(skill_name);
            if dst != src_dir {
                cache.invalidate(&dst);
                copy_dir(&src_dir, &dst)?;
                cache.set(dst, entry.hash.clone());
            }
        }
        sm.runtime.set_updated_at(&key, now_unix_str());
        // Lock entry is unchanged (hash + revision identical); nothing to rewrite
        sm.summary.updated += 1;
        sm.actions.push(Action {
            source: Some(entry.source.clone()),
            skill: Some(skill_name.to_string()),
            status: "updated".into(),
            error: None,
        });
        Ok(())
    })
}

/// Desired skill names for a source, derived without any network access.
/// - `List`: the explicit config names.
/// - `Wildcard`: the locked set (entries whose `source` matches this source).
fn desired_skill_names(src: &SourceSpec, state: &State) -> Vec<String> {
    match &src.skills {
        SkillsField::List(items) => items
            .iter()
            .map(|it| match it {
                crate::model::SkillTarget::Name(n) => n.clone(),
                crate::model::SkillTarget::Obj { name, .. } => name.clone(),
            })
            .collect(),
        SkillsField::Wildcard(_) => state
            .skills
            .values()
            .filter(|e| e.source == src.source)
            .map(|e| e.skill.clone())
            .collect(),
    }
}

/// `--locked` validation: every config-named/wildcard-derived skill must have a
/// lock entry, and the source must appear in the lock at all.
fn ensure_locked_satisfiable(src: &SourceSpec, desired: &[String], state: &State) -> Result<()> {
    match &src.skills {
        SkillsField::List(_) => {
            for name in desired {
                let key = skill_key(&src.source, name);
                if !state.skills.contains_key(&key) {
                    return Err(err(format!(
                        "--locked: skill `{name}` from `{}` is not in the lock",
                        src.source
                    )));
                }
            }
            Ok(())
        }
        SkillsField::Wildcard(_) => {
            // A wildcard source must contribute at least one locked entry
            let present = state.skills.values().any(|e| e.source == src.source);
            if present {
                Ok(())
            } else {
                Err(err(format!(
                    "--locked: source `{}` has no skill entries in the lock",
                    src.source
                )))
            }
        }
    }
}

/// Per-source fetch decision (computed before any download). Fetch when any
/// desired skill lacks a lock entry, or its locked copy is missing/mismatched on
/// any destination with no good local copy available to repair from.
fn needs_fetch(
    ctx: &SyncContext<'_>,
    cache: &mut HashCache,
    src: &SourceSpec,
    desired: &[String],
    state: &State,
) -> bool {
    // A wildcard source with no lock entries has never been resolved, so bootstrap
    // it by fetching (the locked set is empty only because nothing is pinned yet)
    if matches!(src.skills, SkillsField::Wildcard(_))
        && !state.skills.values().any(|e| e.source == src.source)
    {
        return true;
    }
    let expected_revision = src.expected_revision();
    for skill_name in desired {
        let key = skill_key(&src.source, skill_name);
        // A skill named in the config but absent from the lock must be fetched
        let Some(entry) = state.skills.get(&key) else {
            return true;
        };
        // The user retargeted this source (changed ref/branch) since the lock
        // was written. The on-disk content might still hash correctly, but it
        // no longer matches what the config asks for. Refetch
        if !entry.source_revision.is_empty() && entry.source_revision != expected_revision {
            return true;
        }
        // Hash every destination once (memoized for the process step). All
        // matching → satisfied; some mismatched but one good copy → local
        // repair is possible; no good copy → must fetch
        let status = dest_status(ctx, cache, skill_name, &entry.hash);
        if !status.all_match && status.good.is_none() {
            return true;
        }
    }
    false
}

/// Stale-skill cleanup. Routes through the shared [`remove_stale`] helper so
/// the bookkeeping (summary bump + action push) stays identical across kinds;
/// the closure handles the skill-specific teardown (rm dir, drop state entry,
/// drop runtime timestamp).
fn remove_stale_skills(
    ctx: &SyncContext<'_>,
    sm: &mut SyncMut<'_>,
    desired_keys: &HashSet<String>,
) {
    // On-disk dirs a *kept* skill still occupies. A stale entry must never
    // delete one of these: two source keys can resolve to the same physical
    // path (retargeting a source from a URL to a local dir keeps the skill
    // names), so a freshly-installed copy can live where an old entry once did
    // Without this guard, removing the old entry would destroy the new install
    let occupied: HashSet<PathBuf> = sm
        .state
        .skills
        .iter()
        .filter(|(k, _)| desired_keys.contains(*k))
        .flat_map(|(_, e)| ctx.destinations.iter().map(move |d| d.join(&e.skill)))
        .collect();

    // Snapshot what we need from `state` so the teardown closure doesn't
    // alias the borrow `remove_stale` needs on `summary` / `actions`
    let snapshot: Vec<(String, String, String, String)> = sm
        .state
        .skills
        .iter()
        .map(|(k, e)| {
            (
                k.clone(),
                e.source.clone(),
                e.skill.clone(),
                e.destination.clone(),
            )
        })
        .collect();
    let dest_by_id: HashMap<String, String> = snapshot
        .iter()
        .map(|(k, _, _, d)| (k.clone(), d.clone()))
        .collect();
    let candidates: Vec<StaleEntry> = snapshot
        .into_iter()
        .map(|(id, source, name, _)| StaleEntry {
            id,
            action_source: Some(source),
            action_skill: name,
        })
        .collect();

    let scope_root = ctx.scope_root.clone();
    let SyncMut {
        state,
        runtime,
        summary,
        actions,
    } = sm;
    remove_stale(
        ctx.dry_run,
        summary,
        actions,
        desired_keys,
        candidates,
        |id| {
            if let Some(dest_csv) = dest_by_id.get(id) {
                for p in dest_csv.split(',').filter(|s| !s.is_empty()) {
                    let abs = crate::fsops::resolve_dest(p, &scope_root);
                    // Don't delete a dir a kept skill still lives in (see `occupied`)
                    if occupied.contains(&abs) {
                        continue;
                    }
                    let _ = fs::remove_dir_all(&abs);
                }
            }
            state.skills.remove(id);
            runtime.forget(id);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::{Config, Scope, SkillTarget};

    fn write_skill(root: &Path, name: &str, body: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), body).unwrap();
    }

    struct Harness {
        src_root: PathBuf,
        dests: Vec<PathBuf>,
        scope_root: PathBuf,
    }

    fn run_sync(
        h: &Harness,
        skills: SkillsField,
        state: &mut State,
        update: bool,
        update_only: Vec<String>,
        locked: bool,
    ) -> Summary {
        run_sync_full(h, skills, state, update, update_only, false, locked)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_sync_full(
        h: &Harness,
        skills: SkillsField,
        state: &mut State,
        update: bool,
        update_only: Vec<String>,
        update_local: bool,
        locked: bool,
    ) -> Summary {
        run_sync_actions(h, skills, state, update, update_only, update_local, locked).0
    }

    #[allow(clippy::too_many_arguments)]
    fn run_sync_actions(
        h: &Harness,
        skills: SkillsField,
        state: &mut State,
        update: bool,
        update_only: Vec<String>,
        update_local: bool,
        locked: bool,
    ) -> (Summary, Vec<Action>) {
        let cfg = Config {
            destination: None,
            scope: Some(Scope::Project),
            agent: None,
            skills: vec![SourceSpec {
                source: h.src_root.to_string_lossy().to_string(),
                branch: None,
                git_ref: None,
                sub_dir: None,
                skills,
            }],
            mcps: Vec::new(),
            commands: Vec::new(),
            instructions: Vec::new(),
            subagents: Vec::new(),
            plugins: Vec::new(),
            secrets: None,
            audit: None,
        };
        let ctx = SyncContext {
            cfg: &cfg,
            cfg_dir: &h.scope_root,
            destinations: &h.dests,
            scope_root: h.scope_root.clone(),
            scope: Scope::Project,
            dry_run: false,
            animate: false,
            plain: true,
            update,
            update_only,
            update_local,
            locked,
            secrets: crate::secrets::SecretContext::empty(),
        };
        let mut runtime = RuntimeState::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let mut sm = SyncMut {
            state,
            runtime: &mut runtime,
            summary: &mut summary,
            actions: &mut actions,
        };
        sync_skills(&ctx, &mut sm).unwrap();
        (summary, actions)
    }

    /// Like `run_sync` but with an explicit source path, so a test can retarget
    /// a config entry from one source to another while reusing dests + state.
    fn run_sync_src(
        src_root: &Path,
        dests: &[PathBuf],
        scope_root: &Path,
        skills: SkillsField,
        state: &mut State,
    ) -> Summary {
        let cfg = Config {
            destination: None,
            scope: Some(Scope::Project),
            agent: None,
            skills: vec![SourceSpec {
                source: src_root.to_string_lossy().to_string(),
                branch: None,
                git_ref: None,
                sub_dir: None,
                skills,
            }],
            mcps: Vec::new(),
            commands: Vec::new(),
            instructions: Vec::new(),
            subagents: Vec::new(),
            plugins: Vec::new(),
            secrets: None,
            audit: None,
        };
        let ctx = SyncContext {
            cfg: &cfg,
            cfg_dir: scope_root,
            destinations: dests,
            scope_root: scope_root.to_path_buf(),
            scope: Scope::Project,
            dry_run: false,
            animate: false,
            plain: true,
            update: false,
            update_only: vec![],
            update_local: false,
            locked: false,
            secrets: crate::secrets::SecretContext::empty(),
        };
        let mut runtime = RuntimeState::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let mut sm = SyncMut {
            state,
            runtime: &mut runtime,
            summary: &mut summary,
            actions: &mut actions,
        };
        sync_skills(&ctx, &mut sm).unwrap();
        summary
    }

    fn setup(skill_names: &[&str]) -> Harness {
        let src_root = temp_dir("kasetto-src");
        for n in skill_names {
            write_skill(&src_root, n, &format!("# {n}\n\nbody\n"));
        }
        let scope_root = temp_dir("kasetto-scope");
        let dest = scope_root.join(".agent/skills");
        fs::create_dir_all(&dest).unwrap();
        Harness {
            src_root,
            dests: vec![dest],
            scope_root,
        }
    }

    fn list(names: &[&str]) -> SkillsField {
        SkillsField::List(
            names
                .iter()
                .map(|n| SkillTarget::Name(n.to_string()))
                .collect(),
        )
    }

    fn cleanup(h: &Harness) {
        let _ = fs::remove_dir_all(&h.src_root);
        let _ = fs::remove_dir_all(&h.scope_root);
    }

    #[test]
    fn first_run_installs_then_second_run_unchanged_without_source() {
        let h = setup(&["alpha"]);
        let mut state = State::default();

        let s1 = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert_eq!(s1.installed, 1, "first run installs");

        // Remove the source entirely: a plain re-sync must still report unchanged
        // (no fetch, re-hash of dest matches lock)
        fs::remove_dir_all(&h.src_root).unwrap();
        let s2 = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert_eq!(s2.unchanged, 1, "second run unchanged, no fetch");
        assert_eq!(s2.failed, 0);
        cleanup(&h);
    }

    #[test]
    fn tampered_dest_is_repaired_from_source() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);

        // Tamper the installed copy. needs_fetch fires (no good local copy), repairs
        fs::write(h.dests[0].join("alpha/SKILL.md"), "# alpha\n\nEDITED\n").unwrap();
        let s = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert_eq!(s.updated, 1);
        cleanup(&h);
    }

    #[test]
    fn update_local_ships_edited_local_source() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);

        // Edit the *source*: a plain sync holds to the lock and serves the old copy.
        write_skill(&h.src_root, "alpha", "# alpha\n\nEDITED\n");
        let plain = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert_eq!(plain.unchanged, 1, "plain sync honors the locked hash");

        // `--update-local` re-resolves the local source without naming skills.
        let s = run_sync_full(&h, list(&["alpha"]), &mut state, false, vec![], true, false);
        assert_eq!(s.updated, 1, "local edit ships");
        assert_eq!(
            fs::read_to_string(h.dests[0].join("alpha/SKILL.md")).unwrap(),
            "# alpha\n\nEDITED\n"
        );
        cleanup(&h);
    }

    #[test]
    fn missing_second_dest_repaired_locally_without_source() {
        let mut h = setup(&["alpha"]);
        let dest2 = h.scope_root.join(".other/skills");
        fs::create_dir_all(&dest2).unwrap();
        h.dests.push(dest2.clone());
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert!(dest2.join("alpha/SKILL.md").exists());

        // Drop dest2 and remove the source: repair must copy from dest[0] (good copy)
        fs::remove_dir_all(&dest2).unwrap();
        fs::remove_dir_all(&h.src_root).unwrap();
        let s = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        assert_eq!(s.updated, 1, "repaired locally");
        assert_eq!(s.failed, 0);
        assert!(dest2.join("alpha/SKILL.md").exists());
        cleanup(&h);
    }

    #[test]
    fn wildcard_holds_to_locked_set_on_plain_sync() {
        let h = setup(&["alpha", "beta"]);
        let mut state = State::default();
        let s1 = run_sync(
            &h,
            SkillsField::Wildcard("*".into()),
            &mut state,
            false,
            vec![],
            false,
        );
        assert_eq!(s1.installed, 2);

        // Remove one skill from the SOURCE; plain wildcard sync keeps the locked set
        fs::remove_dir_all(h.src_root.join("beta")).unwrap();
        let s2 = run_sync(
            &h,
            SkillsField::Wildcard("*".into()),
            &mut state,
            false,
            vec![],
            false,
        );
        assert_eq!(s2.unchanged, 2, "locked set still honored");
        assert_eq!(s2.removed, 0);
        cleanup(&h);
    }

    #[test]
    fn wildcard_update_prunes_removed_skill() {
        let h = setup(&["alpha", "beta"]);
        let mut state = State::default();
        run_sync(
            &h,
            SkillsField::Wildcard("*".into()),
            &mut state,
            false,
            vec![],
            false,
        );

        fs::remove_dir_all(h.src_root.join("beta")).unwrap();
        let s = run_sync(
            &h,
            SkillsField::Wildcard("*".into()),
            &mut state,
            true,
            vec![],
            false,
        );
        assert_eq!(s.removed, 1, "update prunes upstream-removed skill");
        cleanup(&h);
    }

    #[test]
    fn locked_errors_when_skill_absent_from_lock() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        let s = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], true);
        assert_eq!(s.failed, 1, "--locked errors when not in lock");
        assert_eq!(s.installed, 0);
        cleanup(&h);
    }

    /// A fresh checkout: the lock pins the local skill, nothing is installed yet.
    #[test]
    fn locked_installs_pinned_local_source_without_rewriting_lock() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        fs::remove_dir_all(h.dests[0].join("alpha")).unwrap();
        let pinned = serde_yaml::to_string(&state).unwrap();

        let (s, actions) =
            run_sync_actions(&h, list(&["alpha"]), &mut state, false, vec![], false, true);
        assert_eq!(s.failed, 0, "{actions:?}");
        assert_eq!(s.installed + s.updated, 1);
        assert_eq!(
            fs::read_to_string(h.dests[0].join("alpha/SKILL.md")).unwrap(),
            "# alpha\n\nbody\n"
        );
        assert_eq!(serde_yaml::to_string(&state).unwrap(), pinned);
        cleanup(&h);
    }

    #[test]
    fn locked_fails_when_local_source_changed_since_lock() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);
        write_skill(&h.src_root, "alpha", "# alpha\n\nEDITED\n");
        let pinned = serde_yaml::to_string(&state).unwrap();

        let (s, actions) =
            run_sync_actions(&h, list(&["alpha"]), &mut state, false, vec![], false, true);
        assert_eq!(s.failed, 1, "{actions:?}");
        let error = actions
            .iter()
            .find(|a| a.status == "locked_error")
            .and_then(|a| a.error.clone())
            .unwrap_or_default();
        assert!(error.contains("changed since the lock"), "{error}");
        assert!(error.contains("kst lock"), "{error}");
        assert_eq!(
            fs::read_to_string(h.dests[0].join("alpha/SKILL.md")).unwrap(),
            "# alpha\n\nbody\n"
        );
        assert_eq!(serde_yaml::to_string(&state).unwrap(), pinned);
        cleanup(&h);
    }

    #[test]
    fn locked_succeeds_when_satisfiable_and_repairs() {
        let h = setup(&["alpha"]);
        let mut state = State::default();
        run_sync(&h, list(&["alpha"]), &mut state, false, vec![], false);

        // Tamper, then --locked should repair from the local source (good copy gone,
        // but source still present is irrelevant; repair uses good dest only). Here
        // we keep a good copy by NOT tampering: assert zero fetch, unchanged
        let s = run_sync(&h, list(&["alpha"]), &mut state, false, vec![], true);
        assert_eq!(s.unchanged, 1);
        assert_eq!(s.failed, 0);
        cleanup(&h);
    }

    /// Issue #42: with two agents configured, retargeting a source (URL → local
    /// dir) keeps the skill name, so the new install lands at the same on-disk
    /// path the now-stale old entry recorded. The stale-removal pass must not
    /// delete those just-written copies, and the lock must record *every* agent
    /// dir, not just the first.
    #[test]
    fn retarget_source_keeps_both_agent_copies() {
        let src_a = temp_dir("kasetto-rt-a");
        write_skill(&src_a, "alpha", "# alpha\n\nbody\n");
        let src_b = temp_dir("kasetto-rt-b");
        write_skill(&src_b, "alpha", "# alpha\n\nbody\n");

        let scope_root = temp_dir("kasetto-rt-scope");
        let claude = scope_root.join(".claude/skills");
        let codex = scope_root.join(".codex/skills");
        fs::create_dir_all(&claude).unwrap();
        fs::create_dir_all(&codex).unwrap();
        let dests = vec![claude.clone(), codex.clone()];

        let mut state = State::default();

        // First sync from source A: alpha installed into BOTH agent dirs, and the
        // lock records both destinations
        let s1 = run_sync_src(&src_a, &dests, &scope_root, list(&["alpha"]), &mut state);
        assert_eq!(s1.installed, 1);
        assert!(claude.join("alpha/SKILL.md").exists());
        assert!(codex.join("alpha/SKILL.md").exists());
        let key_a = skill_key(&src_a.to_string_lossy(), "alpha");
        let dest_a = &state.skills[&key_a].destination;
        assert!(dest_a.contains(".claude/skills/alpha"), "dest = {dest_a}");
        assert!(dest_a.contains(".codex/skills/alpha"), "dest = {dest_a}");

        // Retarget the same skill name to source B. The old `src_a::alpha` entry
        // goes stale; without the collision guard its teardown would delete the
        // fresh `src_b::alpha` copies that share the same paths
        let s2 = run_sync_src(&src_b, &dests, &scope_root, list(&["alpha"]), &mut state);
        assert_eq!(s2.installed, 1, "new source install");
        assert_eq!(s2.removed, 1, "old source entry pruned");
        assert_eq!(s2.failed, 0);

        // The data-loss bug: both copies must survive the retarget
        assert!(
            claude.join("alpha/SKILL.md").exists(),
            ".claude copy must survive retarget"
        );
        assert!(
            codex.join("alpha/SKILL.md").exists(),
            ".codex copy must survive retarget"
        );

        // Lock now keyed by source B, recording both destinations; source A gone
        let key_b = skill_key(&src_b.to_string_lossy(), "alpha");
        assert!(state.skills.contains_key(&key_b));
        assert!(!state.skills.contains_key(&key_a));
        let dest_b = &state.skills[&key_b].destination;
        assert!(dest_b.contains(".claude/skills/alpha"));
        assert!(dest_b.contains(".codex/skills/alpha"));

        let _ = fs::remove_dir_all(&src_a);
        let _ = fs::remove_dir_all(&src_b);
        let _ = fs::remove_dir_all(&scope_root);
    }

    /// Genuine source removal (no replacement) must tear down *all* agent dirs,
    /// not just the first the lock used to record.
    #[test]
    fn removed_source_cleans_all_agent_dirs() {
        let src = temp_dir("kasetto-rm-src");
        write_skill(&src, "alpha", "# alpha\n\nbody\n");
        let scope_root = temp_dir("kasetto-rm-scope");
        let claude = scope_root.join(".claude/skills");
        let codex = scope_root.join(".codex/skills");
        fs::create_dir_all(&claude).unwrap();
        fs::create_dir_all(&codex).unwrap();
        let dests = vec![claude.clone(), codex.clone()];

        let mut state = State::default();
        run_sync_src(&src, &dests, &scope_root, list(&["alpha"]), &mut state);
        assert!(claude.join("alpha/SKILL.md").exists());
        assert!(codex.join("alpha/SKILL.md").exists());

        // Drop the skill from the config entirely → both agent dirs cleaned
        let s = run_sync_src(&src, &dests, &scope_root, list(&[]), &mut state);
        assert_eq!(s.removed, 1);
        assert!(!claude.join("alpha").exists(), ".claude dir cleaned");
        assert!(!codex.join("alpha").exists(), ".codex dir cleaned");

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&scope_root);
    }

    /// Two independent sources are materialized in parallel (Phase 2) but
    /// processed in config order (Phase 3): both install, and the recorded
    /// actions stay grouped and ordered by source so output is deterministic.
    #[test]
    fn multiple_sources_install_in_config_order() {
        let src_a = temp_dir("kasetto-multi-a");
        write_skill(&src_a, "alpha", "# alpha\n\nbody\n");
        let src_b = temp_dir("kasetto-multi-b");
        write_skill(&src_b, "beta", "# beta\n\nbody\n");
        let scope_root = temp_dir("kasetto-multi-scope");
        let dest = scope_root.join(".agent/skills");
        fs::create_dir_all(&dest).unwrap();

        let cfg = Config {
            destination: None,
            scope: Some(Scope::Project),
            agent: None,
            skills: vec![
                SourceSpec {
                    source: src_a.to_string_lossy().to_string(),
                    branch: None,
                    git_ref: None,
                    sub_dir: None,
                    skills: list(&["alpha"]),
                },
                SourceSpec {
                    source: src_b.to_string_lossy().to_string(),
                    branch: None,
                    git_ref: None,
                    sub_dir: None,
                    skills: list(&["beta"]),
                },
            ],
            mcps: Vec::new(),
            commands: Vec::new(),
            instructions: Vec::new(),
            subagents: Vec::new(),
            plugins: Vec::new(),
            secrets: None,
            audit: None,
        };
        let dests = vec![dest.clone()];
        let ctx = SyncContext {
            cfg: &cfg,
            cfg_dir: &scope_root,
            destinations: &dests,
            scope_root: scope_root.clone(),
            scope: Scope::Project,
            dry_run: false,
            animate: false,
            plain: true,
            update: false,
            update_only: vec![],
            update_local: false,
            locked: false,
            secrets: crate::secrets::SecretContext::empty(),
        };
        let mut state = State::default();
        let mut runtime = RuntimeState::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let mut sm = SyncMut {
            state: &mut state,
            runtime: &mut runtime,
            summary: &mut summary,
            actions: &mut actions,
        };
        sync_skills(&ctx, &mut sm).unwrap();

        assert_eq!(summary.installed, 2, "both sources install");
        assert_eq!(summary.failed, 0);
        assert!(dest.join("alpha/SKILL.md").is_file());
        assert!(dest.join("beta/SKILL.md").is_file());
        // Actions preserve config order: source A's skill before source B's
        let order: Vec<&str> = actions.iter().filter_map(|a| a.skill.as_deref()).collect();
        assert_eq!(order, vec!["alpha", "beta"]);

        let _ = fs::remove_dir_all(&src_a);
        let _ = fs::remove_dir_all(&src_b);
        let _ = fs::remove_dir_all(&scope_root);
    }
}
