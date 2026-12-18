//! Module that contains the `sync` leg that installs, updates, and prunes agent
//! instruction files.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use crate::error::{Result, err};
use crate::fsops::{hash_file, now_unix, relativize_dest, resolve_instruction_targets};
use crate::instructions::{
    aggregate_files, apply_instruction, block_id, block_name, dest_current, dest_token,
    destination_path, instruction_installed, owned_block_ids, prune_unowned_blocks, teardown_dest,
};
use crate::lock::{AssetEntry, LockFile};
use crate::model::{Action, InstructionTarget, InstructionsField, Summary};
use crate::source::{discover_instructions, materialize_source, resolve_instruction_entry};
use crate::ui::with_spinner_transient;

use super::{
    Selected, StaleEntry, SyncContext, lockable, locked_drift, plan_materialize,
    remove_stale as remove_stale_shared, sync_label_with, update_active_for_source,
};

struct PendingInstruction {
    src_path: PathBuf,
    asset_id: String,
    is_new: bool,
    /// What the lock records once the instruction is written.
    entry: AssetEntry,
}

pub(super) fn sync_instructions(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
) -> Result<()> {
    let targets = resolve_instruction_targets(ctx.cfg, ctx.scope, ctx.cfg_dir)?;
    // Taken before the lock changes, so a file only a retired entry named is
    // still swept
    let files = aggregate_files(lock, &ctx.scope_root, &targets);
    let names = owned_block_ids(lock)
        .iter()
        .map(|id| block_name(id).to_string())
        .collect();
    let desired = install(ctx, lock, summary, actions, &targets)?;
    prune_orphan_blocks(ctx, lock, summary, actions, &files, names, &desired);
    Ok(())
}

/// Install, update and prune the configured instructions against the lock,
/// and return the block id of every instruction the config selects.
fn install(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    targets: &[InstructionTarget],
) -> Result<HashSet<String>> {
    // Dropping the `instructions:` block orphans every installed instruction, so skip
    // the install loop but still run remove_stale with an empty desired-set so the
    // lock and on-disk blocks/files both get cleaned up
    if ctx.cfg.instructions.is_empty() {
        remove_stale(ctx, lock, summary, actions, &HashSet::new());
        return Ok(HashSet::new());
    }

    // No agent in the resolved scope has an instruction target (e.g. only `warp`
    // globally or `openclaw` per-project), yet `instructions:` is still set. Nothing
    // can be installed, so treat previously-installed instructions as orphaned and
    // prune them, same as the empty-config branch above
    if targets.is_empty() {
        remove_stale(ctx, lock, summary, actions, &HashSet::new());
        return Ok(HashSet::new());
    }

    let mut desired_ids = HashSet::new();
    let mut desired_blocks = HashSet::new();
    let mut pending: Vec<PendingInstruction> = Vec::new();
    let mut cleanup_dirs: Vec<PathBuf> = Vec::new();

    for (i, src) in ctx.cfg.instructions.iter().enumerate() {
        let desired_names = desired_instruction_names(src, lock);

        if ctx.locked
            && let Err(e) = ensure_locked_satisfiable_instructions(src, &desired_names, lock)
        {
            summary.failed += 1;
            actions.push(Action {
                source: Some(src.source.clone()),
                skill: None,
                status: "locked_error".into(),
                error: Some(e.to_string()),
            });
            continue;
        }

        let update_active = update_active_for_source(ctx, &src.source, &desired_names);
        // `--locked` cannot fetch a remote source, so there a block written
        // before blocks recorded their source keeps being trusted
        let fetch = update_active
            || needs_fetch_instructions(src, &desired_names, lock, targets, !ctx.locked);

        let fetch = match plan_materialize(ctx, &src.source, fetch) {
            Ok(fetch) => fetch,
            Err(msg) => {
                summary.failed += 1;
                actions.push(Action {
                    source: Some(src.source.clone()),
                    skill: None,
                    status: "locked_error".into(),
                    error: Some(msg),
                });
                continue;
            }
        };

        if !fetch {
            let mut first_in_run = true;
            for name in &desired_names {
                let asset_id = format!("instructions::{}::{}", src.source, name);
                desired_ids.insert(asset_id);
                desired_blocks.insert(block_id(&src.source, name));
                let label = sync_label_with(name, &src.source, ctx.plain, first_in_run);
                first_in_run = false;
                with_spinner_transient(ctx.animate, ctx.plain, &label, || {
                    summary.unchanged += 1;
                    actions.push(Action {
                        source: Some(src.source.clone()),
                        skill: Some(format!("instruction:{name}")),
                        status: "unchanged".into(),
                        error: None,
                    });
                    Ok(())
                })?;
            }
            continue;
        }

        let stage = std::env::temp_dir().join(format!("kasetto-instruction-{}-{}", now_unix(), i));
        let materialized = match materialize_source(&src.as_source_spec(), ctx.cfg_dir, &stage) {
            Ok(m) => m,
            Err(e) => {
                summary.failed += 1;
                actions.push(Action {
                    source: Some(src.source.clone()),
                    skill: None,
                    status: "source_error".into(),
                    error: Some(e.to_string()),
                });
                continue;
            }
        };
        // `source_root` already honors `sub-dir` for both local and remote sources;
        // `cleanup_dir` is the archive root (remote) and must not be used as the
        // discovery root or a configured `sub-dir` would be ignored
        let root = materialized.source_root.as_path();

        let selected = match select(src, root) {
            Ok(selected) => {
                selected.report_broken(&src.source, summary, actions);
                selected.found
            }
            Err(why) => {
                summary.broken += 1;
                actions.push(Action {
                    source: Some(src.source.clone()),
                    skill: Some("instruction".into()),
                    status: "broken".into(),
                    error: Some(why),
                });
                if let Some(d) = materialized.cleanup_dir {
                    cleanup_dirs.push(d);
                }
                continue;
            }
        };

        if ctx.locked
            && let Some(msg) = locked_drift(
                "instruction",
                &src.source,
                &desired_names,
                &selected
                    .iter()
                    .map(|(n, p)| (n.clone(), hash_file(p).unwrap_or_default()))
                    .collect::<Vec<_>>(),
                |n| {
                    lock.get_tracked_asset(
                        "instructions",
                        &format!("instructions::{}::{n}", src.source),
                    )
                    .map(|(h, _)| h)
                },
            )
        {
            summary.failed += 1;
            actions.push(Action {
                source: Some(src.source.clone()),
                skill: None,
                status: "locked_error".into(),
                error: Some(msg),
            });
            if let Some(d) = materialized.cleanup_dir {
                cleanup_dirs.push(d);
            }
            continue;
        }

        let mut first_in_run = true;
        for (name, src_path) in selected {
            let asset_id = format!("instructions::{}::{}", src.source, name);
            desired_ids.insert(asset_id.clone());
            desired_blocks.insert(block_id(&src.source, &name));
            let row_first = first_in_run;
            first_in_run = false;
            let entry = match lock_entry(
                &src.source,
                &name,
                &src_path,
                &materialized.source_revision,
                targets,
                &ctx.scope_root,
            ) {
                Ok((_, entry)) => entry,
                Err(e) => {
                    summary.broken += 1;
                    actions.push(Action {
                        source: Some(src.source.clone()),
                        skill: Some(format!("instruction:{name}")),
                        status: "broken".into(),
                        error: Some(e.to_string()),
                    });
                    continue;
                }
            };

            // Unchanged requires: stored hash matches AND every destination holds
            // what the source renders to (for aggregate files, the managed block),
            // since `kst lock` can move the stored hash without installing anything
            let existing = lock.get_tracked_asset("instructions", &asset_id);
            let is_unchanged = existing
                .as_ref()
                .map(|(h, _)| {
                    h == &entry.hash
                        && targets
                            .iter()
                            .all(|t| instruction_installed(&src_path, t, &src.source, &name))
                })
                .unwrap_or(false);

            if is_unchanged {
                let label = sync_label_with(&name, &src.source, ctx.plain, row_first);
                with_spinner_transient(ctx.animate, ctx.plain, &label, || {
                    summary.unchanged += 1;
                    actions.push(Action {
                        source: Some(src.source.clone()),
                        skill: Some(format!("instruction:{name}")),
                        status: "unchanged".into(),
                        error: None,
                    });
                    Ok(())
                })?;
            } else {
                pending.push(PendingInstruction {
                    src_path,
                    asset_id,
                    is_new: existing.is_none(),
                    entry,
                });
            }
        }

        if let Some(d) = materialized.cleanup_dir {
            cleanup_dirs.push(d);
        }
    }

    // Deferred on a partial failure: `desired_ids` would be missing the failed
    // source's entries. Every `summary.failed` bump happens above, so the count is
    // already final
    //
    // Runs before the install because asset ids carry the source: a pack that
    // moved to a different `source` retires its old id while `file:` targets keep
    // the same path, so pruning afterwards would delete the file the install just
    // wrote. `agg:` targets are unaffected either way, since `block_id` is keyed
    // on (source, name) and the retired block is a different block
    if summary.failed == 0 {
        remove_stale(ctx, lock, summary, actions, &desired_ids);
    }

    apply_pending(ctx, lock, summary, actions, targets, &pending)?;
    for d in cleanup_dirs {
        let _ = fs::remove_dir_all(d);
    }
    Ok(desired_blocks)
}

/// The instructions `src` selects from its fetched tree at `root`. `Err` means
/// the whole source is unusable.
fn select(
    src: &crate::model::InstructionSourceSpec,
    root: &std::path::Path,
) -> std::result::Result<Selected, String> {
    let mut selected = Selected::default();
    match &src.instructions {
        InstructionsField::Wildcard(s) if s == "*" => {
            selected.found = discover_instructions(root)
                .map_err(|e| e.to_string())?
                .into_iter()
                .collect();
            if selected.found.is_empty() {
                selected.broken.push((
                    "instruction".into(),
                    "no instructions found in source (expected instructions/*.md or *.mdc)".into(),
                ));
            }
        }
        InstructionsField::Wildcard(s) => {
            return Err(format!(
                "invalid instructions value \"{s}\": expected \"*\" or a list"
            ));
        }
        InstructionsField::List(entries) => {
            for entry in entries {
                match resolve_instruction_entry(root, entry) {
                    Ok(pair) => selected.found.push(pair),
                    Err(e) => {
                        let name = match entry {
                            crate::model::InstructionEntry::Name(n) => n,
                            crate::model::InstructionEntry::Obj { name, .. } => name,
                        };
                        selected.broken.push((name.clone(), e.to_string()));
                    }
                }
            }
        }
    }
    Ok(selected)
}

/// The lock entry a sync records once instruction `name` is written to every
/// target: the hash of its source file and one `agg:` or `file:` token per
/// target, holding its path relative to `scope_root`.
fn lock_entry(
    source: &str,
    name: &str,
    src_path: &std::path::Path,
    source_revision: &str,
    targets: &[InstructionTarget],
    scope_root: &std::path::Path,
) -> Result<(String, AssetEntry)> {
    let destination: Vec<String> = targets
        .iter()
        .map(|t| dest_token(t, &relativize_dest(&destination_path(t, name), scope_root)))
        .collect();
    Ok((
        format!("instructions::{source}::{name}"),
        AssetEntry {
            kind: "instructions".into(),
            name: name.to_string(),
            hash: hash_file(src_path)?,
            source: source.to_string(),
            destination: destination.join(","),
            source_revision: source_revision.to_string(),
            has_secrets: false,
        },
    ))
}

/// The lock entries a sync records for every instruction `src` selects from
/// its fetched tree at `root`, computed without writing any destination.
pub(crate) fn lock_entries(
    src: &crate::model::InstructionSourceSpec,
    root: &std::path::Path,
    source_revision: &str,
    targets: &[InstructionTarget],
    scope_root: &std::path::Path,
) -> Result<Vec<(String, AssetEntry)>> {
    lockable(&src.source, select(src, root))?
        .iter()
        .map(|(name, path)| {
            lock_entry(
                &src.source,
                name,
                path,
                source_revision,
                targets,
                scope_root,
            )
        })
        .collect()
}

/// Desired instruction names for a source, derived without any network access.
fn desired_instruction_names(
    src: &crate::model::InstructionSourceSpec,
    lock: &LockFile,
) -> Vec<String> {
    match &src.instructions {
        InstructionsField::List(entries) => entries
            .iter()
            .map(|e| match e {
                crate::model::InstructionEntry::Name(n) => n.clone(),
                // `resolve_instruction_entry` strips an explicit `.md`/`.mdc` extension
                // when deriving the asset name; mirror that here so the lock lookup
                // (and `--locked` validation) keys on the same stored name
                crate::model::InstructionEntry::Obj { name, .. } => name
                    .trim_end_matches(".mdc")
                    .trim_end_matches(".md")
                    .to_string(),
            })
            .collect(),
        InstructionsField::Wildcard(s) if s == "*" => lock
            .assets
            .values()
            .filter(|a| a.kind == "instructions" && a.source == src.source)
            .map(|a| a.name.clone())
            .collect(),
        InstructionsField::Wildcard(_) => Vec::new(),
    }
}

/// Per-source fetch decision (computed before any download). Fetch when a
/// wildcard source has never been resolved, when any desired instruction lacks a lock
/// entry, when the source was retargeted, or when any expected destination is
/// missing or holds a block written from another version of the source than the
/// lock records (a transform has no local repair path). A block that records no
/// source is fetched to be checked when `verify_unrecorded`.
fn needs_fetch_instructions(
    src: &crate::model::InstructionSourceSpec,
    desired: &[String],
    lock: &LockFile,
    targets: &[InstructionTarget],
    verify_unrecorded: bool,
) -> bool {
    if matches!(&src.instructions, InstructionsField::Wildcard(s) if s == "*")
        && !lock
            .assets
            .values()
            .any(|a| a.kind == "instructions" && a.source == src.source)
    {
        return true;
    }
    let expected_revision = src.as_source_spec().expected_revision();
    for name in desired {
        let asset_id = format!("instructions::{}::{}", src.source, name);
        let Some(asset) = lock
            .assets
            .get(&asset_id)
            .filter(|a| a.kind == "instructions")
        else {
            return true;
        };
        // An empty hash means `kst lock` repinned the ref without fetching, so what is
        // installed is still the previous ref's content
        if asset.hash.is_empty()
            || (!asset.source_revision.is_empty() && asset.source_revision != expected_revision)
        {
            return true;
        }
        let any_stale = targets
            .iter()
            .any(|t| !dest_current(t, name, &src.source, &asset.hash, !verify_unrecorded));
        if any_stale {
            return true;
        }
    }
    false
}

/// `--locked` validation: every config-named instruction must have a lock entry, and a
/// wildcard source must contribute at least one locked instruction-asset.
fn ensure_locked_satisfiable_instructions(
    src: &crate::model::InstructionSourceSpec,
    desired: &[String],
    lock: &LockFile,
) -> Result<()> {
    match &src.instructions {
        InstructionsField::List(_) => {
            for name in desired {
                let asset_id = format!("instructions::{}::{}", src.source, name);
                if lock.get_tracked_asset("instructions", &asset_id).is_none() {
                    return Err(err(format!(
                        "--locked: instruction `{name}` from `{}` is not in the lock",
                        src.source
                    )));
                }
            }
            Ok(())
        }
        InstructionsField::Wildcard(_) => {
            let present = lock
                .assets
                .values()
                .any(|a| a.kind == "instructions" && a.source == src.source);
            if present {
                Ok(())
            } else {
                Err(err(format!(
                    "--locked: source `{}` has no instruction entries in the lock",
                    src.source
                )))
            }
        }
    }
}

fn apply_pending(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    targets: &[InstructionTarget],
    pending: &[PendingInstruction],
) -> Result<()> {
    let mut last_source = String::new();
    for p in pending {
        let (source, name) = (&p.entry.source, &p.entry.name);
        let first_in_run = *source != last_source;
        last_source = source.clone();
        let label = sync_label_with(name, source, ctx.plain, first_in_run);
        with_spinner_transient(ctx.animate, ctx.plain, &label, || {
            let status = if !p.is_new {
                if ctx.dry_run {
                    "would_update"
                } else {
                    "updated"
                }
            } else if ctx.dry_run {
                "would_install"
            } else {
                "installed"
            };

            if !ctx.dry_run {
                for target in targets {
                    apply_instruction(&p.src_path, target, source, name).map_err(|e| {
                        err(format!(
                            "failed to apply instruction `{name}` to {}: {e}",
                            target.path.display()
                        ))
                    })?;
                }
                lock.save_tracked_asset(&p.asset_id, p.entry.clone());
            }

            if status.contains("install") {
                summary.installed += 1;
            } else {
                summary.updated += 1;
            }
            actions.push(Action {
                source: Some(source.clone()),
                skill: Some(format!("instruction:{name}")),
                status: status.into(),
                error: None,
            });
            Ok(())
        })?;
    }
    Ok(())
}

/// Strip from `files` every managed block that neither the lock nor this run
/// owns, under a name the lock held when the sync began, reporting each id once
/// as a removed instruction. Ownership is the lock as the sync leaves it, so a
/// source that failed keeps its entries and with them its blocks, plus the
/// `desired` blocks, which a dry run never writes into the lock.
fn prune_orphan_blocks(
    ctx: &SyncContext<'_>,
    lock: &LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    files: &[PathBuf],
    mut names: HashSet<String>,
    desired: &HashSet<String>,
) {
    let mut owned = owned_block_ids(lock);
    owned.extend(desired.iter().cloned());
    names.extend(desired.iter().map(|id| block_name(id).to_string()));
    let status = if ctx.dry_run {
        "would_remove"
    } else {
        "removed"
    };
    let mut seen = HashSet::new();
    for path in files {
        for id in prune_unowned_blocks(path, &owned, &names, ctx.dry_run) {
            if !seen.insert(id.clone()) {
                continue;
            }
            summary.removed += 1;
            actions.push(Action {
                source: None,
                skill: Some(format!("instruction:{}", block_name(&id))),
                status: status.into(),
                error: None,
            });
        }
    }
}

fn remove_stale(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    desired_ids: &HashSet<String>,
) {
    // Snapshot (id, source, name, dest_csv) so the teardown closure can strip the
    // right managed block / delete the right file without re-borrowing the lock
    let existing: Vec<(String, String, String, String)> = lock
        .assets
        .iter()
        .filter(|(_, a)| a.kind == "instructions")
        .map(|(id, a)| {
            (
                id.clone(),
                a.source.clone(),
                a.name.clone(),
                a.destination.clone(),
            )
        })
        .collect();

    let meta_by_id: std::collections::HashMap<String, (String, String, String)> = existing
        .iter()
        .map(|(id, source, name, dest)| (id.clone(), (source.clone(), name.clone(), dest.clone())))
        .collect();

    let candidates: Vec<StaleEntry> = existing
        .iter()
        .map(|(id, _, name, _)| StaleEntry {
            id: id.clone(),
            action_source: None,
            action_skill: format!("instruction:{name}"),
        })
        .collect();

    let scope_root = ctx.scope_root.clone();
    remove_stale_shared(
        ctx.dry_run,
        summary,
        actions,
        desired_ids,
        candidates,
        |id| {
            if let Some((source, name, dest_csv)) = meta_by_id.get(id) {
                for token in dest_csv.split(',').filter(|s| !s.is_empty()) {
                    teardown_dest(token, source, name, &scope_root);
                }
            }
            lock.remove_tracked_asset(id);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::{
        Agent, AgentField, Config, InstructionSourceSpec, InstructionsField, Scope,
    };

    fn write(path: &std::path::Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn base_cfg(
        src_root: &std::path::Path,
        agents: Vec<Agent>,
        instructions: InstructionsField,
    ) -> Config {
        Config {
            destination: None,
            scope: Some(Scope::Project),
            agent: Some(AgentField::Many(agents)),
            skills: Vec::new(),
            mcps: Vec::new(),
            commands: Vec::new(),
            instructions: vec![InstructionSourceSpec {
                source: src_root.to_string_lossy().to_string(),
                branch: None,
                git_ref: None,
                sub_dir: None,
                instructions,
            }],
            subagents: Vec::new(),
            plugins: Vec::new(),
            secrets: None,
            audit: None,
        }
    }

    fn make_ctx<'a>(cfg: &'a Config, project: &'a PathBuf, locked: bool) -> SyncContext<'a> {
        SyncContext {
            cfg,
            cfg_dir: project,
            destinations: std::slice::from_ref(project),
            scope_root: project.clone(),
            scope: Scope::Project,
            dry_run: false,
            animate: false,
            plain: true,
            update: false,
            update_only: Vec::new(),
            update_local: false,
            locked,
            secrets: crate::secrets::SecretContext::empty(),
        }
    }

    #[test]
    fn moving_a_pack_to_another_source_keeps_its_instruction_installed() {
        let old_src = temp_dir("kasetto-instr-move-old");
        write(
            &old_src.join("instructions/style.mdc"),
            "---\ndescription: house style\n---\nOLD\n",
        );
        let project = temp_dir("kasetto-instr-move-project");
        fs::create_dir_all(&project).unwrap();

        let agents = vec![Agent::ClaudeCode, Agent::Windsurf];
        let cfg = base_cfg(
            &old_src,
            agents.clone(),
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(
            &make_ctx(&cfg, &project, false),
            &mut lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        assert_eq!(summary.installed, 1);
        let dir_dest = project.join(".windsurf/rules/style.md");
        assert!(dir_dest.is_file());

        // Same instruction name under a different `source`, with new content
        let new_src = temp_dir("kasetto-instr-move-new");
        write(
            &new_src.join("instructions/style.mdc"),
            "---\ndescription: house style\n---\nNEW\n",
        );
        let cfg2 = base_cfg(&new_src, agents, InstructionsField::Wildcard("*".into()));
        let mut summary2 = Summary::default();
        let mut actions2 = Vec::new();
        sync_instructions(
            &make_ctx(&cfg2, &project, false),
            &mut lock,
            &mut summary2,
            &mut actions2,
        )
        .unwrap();

        assert_eq!(summary2.removed, 1, "the old source's lock entry is pruned");

        // Per-file (`file:`) targets share one path across sources, so the prune
        // must not take the file the install just wrote
        assert!(
            dir_dest.is_file(),
            "the dir-format instruction must survive the source move"
        );
        assert!(fs::read_to_string(&dir_dest).unwrap().contains("NEW"));

        // Aggregate (`agg:`) targets key the managed block on (source, name), so
        // the retired source's block is a different block: exactly one survives
        let claude = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(claude.contains("NEW"));
        assert!(!claude.contains("OLD"));
        assert_eq!(claude.matches(" START -->").count(), 1);

        assert_eq!(
            lock.assets
                .values()
                .filter(|a| a.kind == "instructions")
                .count(),
            1
        );

        let _ = fs::remove_dir_all(&old_src);
        let _ = fs::remove_dir_all(&new_src);
        let _ = fs::remove_dir_all(&project);
    }

    fn claude_sync(cfg: &Config, project: &PathBuf, lock: &mut LockFile) -> Summary {
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(
            &make_ctx(cfg, project, false),
            lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        summary
    }

    #[test]
    fn a_lock_that_moved_to_new_source_text_rewrites_the_stale_block() {
        let src = temp_dir("kasetto-instr-shared-lock-src");
        let file = src.join("instructions/style.md");
        write(&file, "## Style\n\ntext v1\n");
        let project = temp_dir("kasetto-instr-shared-lock-project");
        fs::create_dir_all(&project).unwrap();
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::List(vec![crate::model::InstructionEntry::Name("style".into())]),
        );
        let mut lock = LockFile::default();
        assert_eq!(claude_sync(&cfg, &project, &mut lock).installed, 1);

        // The source moves on and a lock written elsewhere already records it,
        // as a lock committed and pulled onto this machine would
        write(&file, "## Style\n\ntext v2\n");
        let id = format!("instructions::{}::style", src.to_string_lossy());
        lock.assets.get_mut(&id).unwrap().hash = hash_file(&file).unwrap();

        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!(summary.updated, 1);
        let claude_md = project.join("CLAUDE.md");
        let installed = fs::read_to_string(&claude_md).unwrap();
        assert!(installed.contains("text v2"));
        assert!(!installed.contains("text v1"));

        // Converged: the next sync reads nothing new and writes nothing
        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!((summary.updated, summary.unchanged), (0, 1));
        assert_eq!(fs::read_to_string(&claude_md).unwrap(), installed);

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_source_move_the_lock_already_carries_leaves_no_orphan_block() {
        let old_src = temp_dir("kasetto-instr-rekey-old");
        write(&old_src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-rekey-project");
        write(&project.join("CLAUDE.md"), "# Mine\n");
        let field = || InstructionsField::Wildcard("*".into());
        let mut lock = LockFile::default();
        claude_sync(
            &base_cfg(&old_src, vec![Agent::ClaudeCode], field()),
            &project,
            &mut lock,
        );

        // The pack moves, and the lock's key moves with it in the same commit
        let new_src = temp_dir("kasetto-instr-rekey-new");
        write(&new_src.join("instructions/style.md"), "## Style\n\nbody\n");
        let (old, new) = (old_src.to_string_lossy(), new_src.to_string_lossy());
        let mut entry = lock
            .assets
            .remove(&format!("instructions::{old}::style"))
            .unwrap();
        entry.source = new.to_string();
        lock.assets
            .insert(format!("instructions::{new}::style"), entry);

        let summary = claude_sync(
            &base_cfg(&new_src, vec![Agent::ClaudeCode], field()),
            &project,
            &mut lock,
        );
        assert_eq!(
            summary.removed, 1,
            "the old key's block is reported removed"
        );
        let claude = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(claude.starts_with("# Mine\n"));
        assert_eq!(
            crate::instructions::scan_managed_block_ids(&claude),
            vec![block_id(&new, "style")]
        );

        let _ = fs::remove_dir_all(&old_src);
        let _ = fs::remove_dir_all(&new_src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_marker_quoted_in_an_instruction_is_not_pruned() {
        let src = temp_dir("kasetto-instr-quoted-src");
        let body = "Blocks look like\n<!-- kasetto:instruction:demo-1234abcd START -->\nx\n<!-- kasetto:instruction:demo-1234abcd END -->\n";
        write(&src.join("instructions/markers.md"), body);
        let project = temp_dir("kasetto-instr-quoted-project");
        fs::create_dir_all(&project).unwrap();
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        claude_sync(&cfg, &project, &mut lock);
        let installed = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(installed.contains("demo-1234abcd END"));

        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!((summary.removed, summary.unchanged), (0, 1));
        assert_eq!(
            fs::read_to_string(project.join("CLAUDE.md")).unwrap(),
            installed
        );

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn sync_writes_aggregate_and_dir_formats_then_prunes() {
        let src_root = temp_dir("kasetto-instruction-src");
        write(
            &src_root.join("instructions/style.mdc"),
            "---\ndescription: house style\nglobs: \"*.rs\"\n---\nUse tabs.\n",
        );

        let project = temp_dir("kasetto-instruction-proj");
        fs::create_dir_all(&project).unwrap();
        // Pre-existing user CLAUDE.md content that must survive
        write(&project.join("CLAUDE.md"), "# Project\n\nUser notes.\n");

        let cfg = base_cfg(
            &src_root,
            vec![Agent::ClaudeCode, Agent::Cursor, Agent::Windsurf],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let ctx = make_ctx(&cfg, &project, false);
        sync_instructions(&ctx, &mut lock, &mut summary, &mut actions).unwrap();
        assert_eq!(summary.installed, 1);

        // Claude aggregate: managed block added, user content preserved
        let claude = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(claude.contains("User notes."));
        assert!(claude.contains("Use tabs."));
        assert!(claude.contains("kasetto:instruction:style-"));
        // Cursor mdc: per-instruction file with reconstructed frontmatter
        let cursor = fs::read_to_string(project.join(".cursor/rules/style.mdc")).unwrap();
        assert!(cursor.contains("globs: *.rs"));
        // Windsurf plain dir: body only
        let windsurf = fs::read_to_string(project.join(".windsurf/rules/style.md")).unwrap();
        assert!(!windsurf.contains("description:"));
        assert!(windsurf.contains("Use tabs."));

        // One instructions asset tracked
        assert_eq!(
            lock.assets
                .values()
                .filter(|a| a.kind == "instructions")
                .count(),
            1
        );

        // Drop the instructions: remove_stale strips the block + deletes the dir files
        let mut summary2 = Summary::default();
        let mut actions2 = Vec::new();
        remove_stale(
            &ctx,
            &mut lock,
            &mut summary2,
            &mut actions2,
            &HashSet::new(),
        );
        let claude2 = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(claude2.contains("User notes."));
        assert!(!claude2.contains("Use tabs."));
        assert!(!project.join(".cursor/rules/style.mdc").exists());
        assert!(!project.join(".windsurf/rules/style.md").exists());

        let _ = fs::remove_dir_all(&src_root);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn second_run_unchanged_without_source_no_fetch() {
        let src_root = temp_dir("kasetto-instruction-src2");
        write(&src_root.join("instructions/style.md"), "---\n---\nbody\n");
        let project = temp_dir("kasetto-instruction-proj2");
        fs::create_dir_all(&project).unwrap();

        let cfg = base_cfg(
            &src_root,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let ctx = make_ctx(&cfg, &project, false);
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(&ctx, &mut lock, &mut summary, &mut actions).unwrap();
        assert_eq!(summary.installed, 1);

        fs::remove_dir_all(&src_root).unwrap();
        let mut summary2 = Summary::default();
        let mut actions2 = Vec::new();
        sync_instructions(&ctx, &mut lock, &mut summary2, &mut actions2).unwrap();
        assert_eq!(summary2.unchanged, 1);
        assert_eq!(summary2.failed, 0);
        assert_eq!(summary2.removed, 0);

        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn reconfig_to_targetless_agent_prunes_installed_instructions() {
        let src_root = temp_dir("kasetto-instruction-src4");
        write(&src_root.join("instructions/style.md"), "---\n---\nbody\n");
        let project = temp_dir("kasetto-instruction-proj4");
        fs::create_dir_all(&project).unwrap();
        write(&project.join("CLAUDE.md"), "# Project\n\nUser notes.\n");

        // First sync installs into Claude's aggregate CLAUDE.md
        let cfg = base_cfg(
            &src_root,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let ctx = make_ctx(&cfg, &project, false);
        sync_instructions(&ctx, &mut lock, &mut summary, &mut actions).unwrap();
        assert_eq!(summary.installed, 1);
        assert!(
            fs::read_to_string(project.join("CLAUDE.md"))
                .unwrap()
                .contains("body")
        );

        // Reconfigure to OpenClaw (no project instruction target) while keeping
        // `instructions:` set: the orphaned managed block + lock entry must be pruned
        let cfg2 = base_cfg(
            &src_root,
            vec![Agent::OpenClaw],
            InstructionsField::Wildcard("*".into()),
        );
        let ctx2 = make_ctx(&cfg2, &project, false);
        let mut summary2 = Summary::default();
        let mut actions2 = Vec::new();
        sync_instructions(&ctx2, &mut lock, &mut summary2, &mut actions2).unwrap();
        assert_eq!(summary2.removed, 1);
        let claude = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(claude.contains("User notes."));
        assert!(!claude.contains("body"));
        assert_eq!(
            lock.assets
                .values()
                .filter(|a| a.kind == "instructions")
                .count(),
            0
        );

        let _ = fs::remove_dir_all(&src_root);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn explicit_extension_object_entry_is_unchanged_on_second_sync() {
        let src_root = temp_dir("kasetto-instruction-src5");
        write(
            &src_root.join("house/style.mdc"),
            "---\ndescription: x\n---\nbody\n",
        );
        let project = temp_dir("kasetto-instruction-proj5");
        fs::create_dir_all(&project).unwrap();

        // Object entry carries an explicit `.mdc` extension; the resolver stores the
        // asset under the stripped name, so desired-name derivation must strip too;
        // otherwise the second sync re-fetches/re-installs instead of being unchanged
        let cfg = {
            let mut c = base_cfg(
                &src_root,
                vec![Agent::ClaudeCode],
                InstructionsField::Wildcard("*".into()),
            );
            c.instructions[0].instructions =
                InstructionsField::List(vec![crate::model::InstructionEntry::Obj {
                    name: "style.mdc".into(),
                    path: Some("house".into()),
                }]);
            c
        };
        let mut lock = LockFile::default();
        let ctx = make_ctx(&cfg, &project, false);

        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(&ctx, &mut lock, &mut summary, &mut actions).unwrap();
        assert_eq!(summary.installed, 1);
        assert!(
            lock.get_tracked_asset(
                "instructions",
                &format!("instructions::{}::style", src_root.to_string_lossy())
            )
            .is_some()
        );

        let mut summary2 = Summary::default();
        let mut actions2 = Vec::new();
        sync_instructions(&ctx, &mut lock, &mut summary2, &mut actions2).unwrap();
        assert_eq!(summary2.unchanged, 1);
        assert_eq!(summary2.installed, 0);
        assert_eq!(summary2.updated, 0);

        let _ = fs::remove_dir_all(&src_root);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn locked_errors_when_instruction_absent_from_lock() {
        let src_root = temp_dir("kasetto-instruction-src3");
        write(&src_root.join("instructions/style.md"), "---\n---\nbody\n");
        let project = temp_dir("kasetto-instruction-proj3");
        fs::create_dir_all(&project).unwrap();

        let cfg = base_cfg(
            &src_root,
            vec![Agent::ClaudeCode],
            InstructionsField::List(vec![crate::model::InstructionEntry::Name("style".into())]),
        );
        let mut lock = LockFile::default();
        let ctx = make_ctx(&cfg, &project, true);
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(&ctx, &mut lock, &mut summary, &mut actions).unwrap();
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.installed, 0);

        let _ = fs::remove_dir_all(&src_root);
        let _ = fs::remove_dir_all(&project);
    }

    // == Blocks the Sweep Must Keep or Count ==

    fn sync_with(
        cfg: &Config,
        project: &PathBuf,
        lock: &mut LockFile,
        dry_run: bool,
        locked: bool,
    ) -> (Summary, Vec<Action>) {
        let mut ctx = make_ctx(cfg, project, locked);
        ctx.dry_run = dry_run;
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_instructions(&ctx, lock, &mut summary, &mut actions).unwrap();
        (summary, actions)
    }

    fn marker_pair(id: &str, body: &str) -> String {
        format!(
            "<!-- kasetto:instruction:{id} START -->\n{body}\n<!-- kasetto:instruction:{id} END -->\n"
        )
    }

    /// Re-key the lock's `style` entry from `old` to `new`, as a pull of a
    /// lock whose source moved does.
    fn move_style_entry(lock: &mut LockFile, old: &str, new: &str) {
        let mut entry = lock
            .assets
            .remove(&format!("instructions::{old}::style"))
            .unwrap();
        entry.source = new.to_string();
        lock.assets
            .insert(format!("instructions::{new}::style"), entry);
    }

    #[test]
    fn a_marker_pair_under_a_name_the_lock_does_not_own_survives_sync() {
        let src = temp_dir("kasetto-instr-foreign-name-src");
        write(&src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-foreign-name-project");
        let mine = format!(
            "# Mine\n\n{}\nMore of my notes.\n",
            marker_pair("comment-punctuation-1a2b3c4d", "MY EXAMPLE TEXT")
        );
        write(&project.join("CLAUDE.md"), &mine);
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!(summary.removed, 0);
        let after = fs::read_to_string(project.join("CLAUDE.md")).unwrap();
        assert!(after.starts_with(&mine));

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_config_without_instructions_leaves_the_shared_file_alone() {
        let project = temp_dir("kasetto-instr-none-project");
        let mine = format!(
            "# Mine\n\n{}",
            marker_pair("comment-punctuation-1a2b3c4d", "MY EXAMPLE TEXT")
        );
        write(&project.join("CLAUDE.md"), &mine);
        let mut cfg = base_cfg(
            &project,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        cfg.instructions.clear();
        let mut lock = LockFile::default();
        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!(summary.removed, 0);
        assert_eq!(fs::read_to_string(project.join("CLAUDE.md")).unwrap(), mine);

        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_fenced_example_named_like_an_installed_instruction_survives_sync() {
        let src = temp_dir("kasetto-instr-fenced-src");
        write(&src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-fenced-project");
        let mine = format!(
            "# Mine\n\n````markdown\n```\n{}````\n\n~~~\n{}~~~\n",
            marker_pair("style-1a2b3c4d", "BACKTICK EXAMPLE"),
            marker_pair("style-5e6f7a8b", "TILDE EXAMPLE")
        );
        write(&project.join("CLAUDE.md"), &mine);
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        let summary = claude_sync(&cfg, &project, &mut lock);
        assert_eq!((summary.installed, summary.removed), (1, 0));
        assert!(
            fs::read_to_string(project.join("CLAUDE.md"))
                .unwrap()
                .starts_with(&mine)
        );

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn markers_quoted_in_inline_or_indented_code_survive_sync() {
        let src = temp_dir("kasetto-instr-inline-src");
        write(&src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-inline-project");
        let mine = "# Mine\n\n\
            A block opens with `<!-- kasetto:instruction:style-deadbeef START -->`, my\n\
            important paragraph sits here, and it closes with\n\
            `<!-- kasetto:instruction:style-deadbeef END -->`.\n\n    \
            <!-- kasetto:instruction:style-cafef00d START -->\n    \
            indented code example\n    \
            <!-- kasetto:instruction:style-cafef00d END -->\n";
        write(&project.join("CLAUDE.md"), mine);
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        let mut lock = LockFile::default();
        for _ in 0..2 {
            let summary = claude_sync(&cfg, &project, &mut lock);
            assert_eq!(summary.removed, 0);
            assert!(
                fs::read_to_string(project.join("CLAUDE.md"))
                    .unwrap()
                    .starts_with(mine)
            );
        }

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn stripping_an_orphan_keeps_a_fenced_copy_of_it() {
        let old_src = temp_dir("kasetto-instr-fenced-copy-old");
        write(
            &old_src.join("instructions/style.md"),
            "## Style\n\nOLD BODY\n",
        );
        let project = temp_dir("kasetto-instr-fenced-copy-project");
        fs::create_dir_all(&project).unwrap();
        let field = || InstructionsField::Wildcard("*".into());
        let mut lock = LockFile::default();
        claude_sync(
            &base_cfg(&old_src, vec![Agent::ClaudeCode], field()),
            &project,
            &mut lock,
        );
        // The user documents the block by pasting a copy of it above the real one
        let claude = project.join("CLAUDE.md");
        let installed = fs::read_to_string(&claude).unwrap();
        let example = format!("# Mine\n\n```markdown\n{installed}```\n");
        fs::write(&claude, format!("{example}\n{installed}")).unwrap();

        let new_src = temp_dir("kasetto-instr-fenced-copy-new");
        write(
            &new_src.join("instructions/style.md"),
            "## Style\n\nOLD BODY\n",
        );
        let (old, new) = (old_src.to_string_lossy(), new_src.to_string_lossy());
        move_style_entry(&mut lock, &old, &new);
        let summary = claude_sync(
            &base_cfg(&new_src, vec![Agent::ClaudeCode], field()),
            &project,
            &mut lock,
        );
        assert_eq!(summary.removed, 1);
        let after = fs::read_to_string(&claude).unwrap();
        assert!(
            after.starts_with(&example),
            "the fenced copy was cut:\n{after}"
        );
        assert_eq!(
            crate::instructions::scan_managed_block_ids(&after),
            vec![block_id(&new, "style")]
        );

        let _ = fs::remove_dir_all(&old_src);
        let _ = fs::remove_dir_all(&new_src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_dry_run_reports_the_same_removals_as_the_real_run() {
        let src = temp_dir("kasetto-instr-dry-src");
        write(&src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-dry-project");
        fs::create_dir_all(&project).unwrap();
        let cfg = base_cfg(
            &src,
            vec![Agent::ClaudeCode],
            InstructionsField::Wildcard("*".into()),
        );
        claude_sync(&cfg, &project, &mut LockFile::default());

        // The lock is lost, or never committed, while CLAUDE.md keeps the block
        let (dry, _) = sync_with(&cfg, &project, &mut LockFile::default(), true, false);
        let (real, _) = sync_with(&cfg, &project, &mut LockFile::default(), false, false);
        assert_eq!((dry.removed, real.removed), (0, 0));

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn an_orphan_of_an_instruction_the_config_drops_is_stripped() {
        let old_src = temp_dir("kasetto-instr-drop-old");
        write(&old_src.join("instructions/style.md"), "## Style\n\nOLD\n");
        let project = temp_dir("kasetto-instr-drop-project");
        write(&project.join("CLAUDE.md"), "# Mine\n");
        let field = || InstructionsField::Wildcard("*".into());
        let mut lock = LockFile::default();
        claude_sync(
            &base_cfg(&old_src, vec![Agent::ClaudeCode], field()),
            &project,
            &mut lock,
        );
        // The lock moved to a new source, then the config drops the instruction
        let new_src = temp_dir("kasetto-instr-drop-new");
        let (old, new) = (old_src.to_string_lossy(), new_src.to_string_lossy());
        move_style_entry(&mut lock, &old, &new);
        let mut cfg = base_cfg(&new_src, vec![Agent::ClaudeCode], field());
        cfg.instructions.clear();

        let (dry, _) = sync_with(&cfg, &project, &mut lock, true, false);
        let (real, _) = sync_with(&cfg, &project, &mut lock, false, false);
        assert_eq!((dry.removed, real.removed), (2, 2));
        assert_eq!(
            fs::read_to_string(project.join("CLAUDE.md")).unwrap(),
            "# Mine\n"
        );

        let _ = fs::remove_dir_all(&old_src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn two_locks_writing_one_file_keep_each_others_blocks() {
        // A project rooted at $HOME (Junie) or at ~/.claude shares its
        // aggregate file with the global scope
        let src_a = temp_dir("kasetto-instr-two-locks-a");
        write(&src_a.join("instructions/alpha.md"), "## Alpha\n\nALPHA\n");
        let src_b = temp_dir("kasetto-instr-two-locks-b");
        write(&src_b.join("instructions/beta.md"), "## Beta\n\nBETA\n");
        let shared = temp_dir("kasetto-instr-two-locks-shared");
        fs::create_dir_all(&shared).unwrap();
        let star = || InstructionsField::Wildcard("*".into());
        claude_sync(
            &base_cfg(&src_a, vec![Agent::ClaudeCode], star()),
            &shared,
            &mut LockFile::default(),
        );
        let b = claude_sync(
            &base_cfg(&src_b, vec![Agent::ClaudeCode], star()),
            &shared,
            &mut LockFile::default(),
        );
        assert_eq!(b.removed, 0);
        let after = fs::read_to_string(shared.join("CLAUDE.md")).unwrap();
        assert!(after.contains("ALPHA") && after.contains("BETA"));

        let _ = fs::remove_dir_all(&src_a);
        let _ = fs::remove_dir_all(&src_b);
        let _ = fs::remove_dir_all(&shared);
    }

    #[test]
    fn one_orphan_in_two_aggregate_files_counts_once() {
        let old_src = temp_dir("kasetto-instr-count-old");
        write(&old_src.join("instructions/style.md"), "## Style\n\nbody\n");
        let project = temp_dir("kasetto-instr-count-project");
        fs::create_dir_all(&project).unwrap();
        let agents = || vec![Agent::ClaudeCode, Agent::Codex];
        let star = || InstructionsField::Wildcard("*".into());
        let mut lock = LockFile::default();
        claude_sync(&base_cfg(&old_src, agents(), star()), &project, &mut lock);
        let new_src = temp_dir("kasetto-instr-count-new");
        write(&new_src.join("instructions/style.md"), "## Style\n\nbody\n");
        move_style_entry(
            &mut lock,
            &old_src.to_string_lossy(),
            &new_src.to_string_lossy(),
        );

        let (summary, actions) = sync_with(
            &base_cfg(&new_src, agents(), star()),
            &project,
            &mut lock,
            false,
            false,
        );
        let removed: Vec<_> = actions.iter().filter(|a| a.status == "removed").collect();
        assert_eq!((summary.removed, removed.len()), (1, 1));
        for file in ["CLAUDE.md", "AGENTS.md"] {
            let text = fs::read_to_string(project.join(file)).unwrap();
            assert_eq!(crate::instructions::scan_managed_block_ids(&text).len(), 1);
        }

        let _ = fs::remove_dir_all(&old_src);
        let _ = fs::remove_dir_all(&new_src);
        let _ = fs::remove_dir_all(&project);
    }

    /// A project whose `CLAUDE.md` holds the block of a remote instruction
    /// `style`, recording `recorded` as its source hash, and a lock whose entry
    /// for it holds hash `h2`.
    fn locked_remote_fixture(recorded: Option<&str>) -> (PathBuf, Config, LockFile) {
        let project = temp_dir("kasetto-instr-locked-remote");
        let source = "https://github.com/example/pack";
        let id = block_id(source, "style");
        let line = recorded
            .map(|h| format!("<!-- kasetto:instruction:{id} source-sha256:{h} -->\n"))
            .unwrap_or_default();
        write(
            &project.join("CLAUDE.md"),
            &marker_pair(&id, &format!("{line}OLD")),
        );
        let mut cfg = base_cfg(
            &project,
            vec![Agent::ClaudeCode],
            InstructionsField::List(vec![crate::model::InstructionEntry::Name("style".into())]),
        );
        cfg.instructions[0].source = source.into();
        let mut lock = LockFile::default();
        lock.save_tracked_asset(
            &format!("instructions::{source}::style"),
            AssetEntry {
                kind: "instructions".into(),
                name: "style".into(),
                hash: "h2".into(),
                source: source.into(),
                destination: "agg:CLAUDE.md".into(),
                source_revision: String::new(),
                has_secrets: false,
            },
        );
        (project, cfg, lock)
    }

    #[test]
    fn locked_fails_a_remote_source_whose_block_is_behind_the_lock() {
        let (project, cfg, mut lock) = locked_remote_fixture(Some("h1"));
        let (summary, actions) = sync_with(&cfg, &project, &mut lock, false, true);
        assert_eq!((summary.failed, summary.unchanged), (1, 0));
        assert!(
            actions[0]
                .error
                .as_deref()
                .is_some_and(|e| e.contains("--locked forbids fetching"))
        );

        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn locked_trusts_a_remote_block_written_before_blocks_recorded_their_source() {
        let (project, cfg, mut lock) = locked_remote_fixture(None);
        let (summary, _) = sync_with(&cfg, &project, &mut lock, false, true);
        assert_eq!((summary.failed, summary.unchanged), (0, 1));

        let _ = fs::remove_dir_all(&project);
    }
}
