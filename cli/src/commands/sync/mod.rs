//! Package that contains `kasetto sync`, which installs, updates, and prunes
//! assets so destinations match the config.

mod agents;
pub(crate) mod batch;
mod commands;
mod gate;
mod instructions;
mod mcps;
mod plugins;
mod skills;

pub(crate) use agents::lock_entries as agent_lock_entries;
pub(crate) use commands::lock_entries as command_lock_entries;
pub(crate) use instructions::lock_entries as instruction_lock_entries;
pub(crate) use mcps::{inline_mcp_lock_asset, lock_entries as mcp_lock_entries};
pub(crate) use plugins::lock_entries as plugin_lock_entries;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::colors::{ACCENT, ATTENTION, ERROR, RESET, SECONDARY, SUCCESS};
use crate::commands::Outcome;
use crate::error::Result;
use crate::fsops::{load_config_any, now_unix, now_unix_str, resolve_destinations, scope_root};
use crate::lock::{LockFile, load_lock, save_lock};
use crate::model::{
    Action, Config, Report, Scope, State, Summary, resolve_scope, scope_defaults_to_global,
};
use crate::state::{RuntimeState, load_runtime_state, save_runtime_state};
use crate::ui::{
    action_glyph, animations_enabled, pluralize, print_json, print_source_header,
    print_status_leaf, print_sync_chips, short_source, status_detail,
};

pub(super) struct SyncContext<'a> {
    pub(super) cfg: &'a Config,
    pub(super) cfg_dir: &'a Path,
    pub(super) destinations: &'a [PathBuf],
    /// Root that lock `destination` paths are stored relative to.
    pub(super) scope_root: PathBuf,
    pub(super) scope: Scope,
    pub(super) dry_run: bool,
    pub(super) animate: bool,
    pub(super) plain: bool,
    /// `--update`: re-resolve moving refs and rewrite locked hashes.
    pub(super) update: bool,
    /// `--update <name>...`: when non-empty, only sources providing these
    /// assets (skill, MCP, command, instruction, agent, or plugin names) are re-resolved.
    pub(super) update_only: Vec<String>,
    /// `--update-local`: re-resolve every local-path source, no names needed.
    pub(super) update_local: bool,
    /// `--locked`/`--frozen`: never fetch; error if the lock cannot satisfy the config.
    pub(super) locked: bool,
    /// Resolves `${kst_...}` secret placeholders in MCP configs at write time.
    pub(super) secrets: crate::secrets::SecretContext,
}

/// Bundle of the mutable bookkeeping state threaded through the skill sync
/// path. Replaces what used to be four separate `&mut` parameters.
pub(super) struct SyncMut<'a> {
    pub(super) state: &'a mut State,
    pub(super) runtime: &'a mut RuntimeState,
    pub(super) summary: &'a mut Summary,
    pub(super) actions: &'a mut Vec<Action>,
}

/// One stale asset candidate processed by [`remove_stale`].
///
/// `action_source` matches what the original per-kind helper emitted: skills
/// preserve the locked `entry.source`; commands/MCPs emit `None`.
/// `action_skill` is the pre-formatted action label (e.g. `"alpha"`,
/// `"command:foo"`, `"mcp:github.json"`).
pub(super) struct StaleEntry {
    pub(super) id: String,
    pub(super) action_source: Option<String>,
    pub(super) action_skill: String,
}

/// Shared orphan-cleanup pass: bumps `summary.removed`, pushes a `removed` or
/// `would_remove` action, and (when not a dry run) invokes `on_remove` so each
/// caller can drop its lock/state entry plus tear down on-disk artifacts.
pub(super) fn remove_stale<F>(
    dry_run: bool,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    desired_ids: &HashSet<String>,
    candidates: Vec<StaleEntry>,
    mut on_remove: F,
) where
    F: FnMut(&str),
{
    for entry in candidates {
        if desired_ids.contains(&entry.id) {
            continue;
        }
        let status = if dry_run { "would_remove" } else { "removed" };
        if !dry_run {
            on_remove(&entry.id);
        }
        summary.removed += 1;
        actions.push(Action {
            source: entry.action_source,
            skill: Some(entry.action_skill),
            status: status.into(),
            error: None,
        });
    }
}

/// What one fetched source yields for an asset kind, as both a sync and
/// `kst lock` read it.
#[derive(Default)]
pub(super) struct Selected {
    /// Each asset found, by name, with its source file.
    pub(super) found: Vec<(String, PathBuf)>,
    /// Each asset the source could not provide: its action label and why.
    pub(super) broken: Vec<(String, String)>,
}

impl Selected {
    /// Count and record each asset the source could not provide as `broken`.
    pub(super) fn report_broken(
        &self,
        source: &str,
        summary: &mut Summary,
        actions: &mut Vec<Action>,
    ) {
        for (label, why) in &self.broken {
            summary.broken += 1;
            actions.push(Action {
                source: Some(source.to_string()),
                skill: Some(label.clone()),
                status: "broken".into(),
                error: Some(why.clone()),
            });
        }
    }
}

/// The assets a source yields for `kst lock`, which pins all of a source or
/// none of it: an unusable source, or any asset it cannot provide, aborts the
/// lock before writing, as a missing skill does.
pub(super) fn lockable(
    source: &str,
    selected: std::result::Result<Selected, String>,
) -> Result<Vec<(String, PathBuf)>> {
    let selected = selected.map_err(|why| crate::error::err(format!("{source}: {why}")))?;
    match selected.broken.first() {
        Some((_, why)) => Err(crate::error::err(format!("{source}: {why}"))),
        None => Ok(selected.found),
    }
}

/// Options for the `sync` command.
pub(crate) struct SyncOptions<'a> {
    pub config_path: &'a str,
    pub dry_run: bool,
    pub quiet: bool,
    pub as_json: bool,
    pub plain: bool,
    pub verbose: u8,
    pub scope_override: Option<Scope>,
    pub update: bool,
    pub update_only: Vec<String>,
    pub update_local: bool,
    pub locked: bool,
    pub allow_missing_secrets: bool,
    /// `--audit [LEVEL]`: gate threshold, overriding `audit.fail-on`.
    pub audit: Option<crate::audit::RiskLevel>,
    /// `--no-audit`: skip the gate even when the config sets a threshold.
    pub no_audit: bool,
    /// `--fail-on-unverified`: when the gate runs, an unverifiable asset fails
    /// it instead of only warning. Also set by `audit.fail-on-unverified`.
    pub fail_on_unverified: bool,
}

pub(crate) fn run(opts: &SyncOptions<'_>) -> Result<Outcome> {
    check_flags(opts)?;
    let started = Instant::now();
    let unit = load_unit(opts.config_path, opts.scope_override)?;
    let synced = sync_unit(&unit, opts, started)?;
    if opts.as_json {
        print_json(&synced.report)?;
    } else if !opts.quiet {
        print_synced(&synced, opts);
    }
    Ok(finish(&synced.report, opts.plain))
}

/// Reject flag combinations that contradict each other before anything loads.
fn check_flags(opts: &SyncOptions<'_>) -> Result<()> {
    if opts.locked && opts.update {
        return Err(crate::error::err(
            "`--locked`/`--frozen` and `--update` are contradictory: \
             --update fetches to re-resolve refs, --locked forbids fetching",
        ));
    }
    if opts.locked && opts.update_local {
        return Err(crate::error::err(
            "`--locked`/`--frozen` and `--update-local` are contradictory: \
             --update-local re-resolves local sources and rewrites the lock, \
             --locked requires the lock to stand as-is",
        ));
    }
    Ok(())
}

/// One config ready to sync: loaded, with its scope and destinations resolved.
/// Its lock file and stale cleanup follow from `scope` and `cfg_dir`.
pub(super) struct Unit {
    cfg: Config,
    cfg_dir: PathBuf,
    label: String,
    scope: Scope,
    /// Global only because the config sets no `scope:`, so a sync that would
    /// prune the global install is refused (`refuse_default_scope_prune`).
    defaults_to_global: bool,
    /// Synced as one of several configs, where `--project` and `--global`
    /// are refused, so the default-scope refusal does not suggest them.
    in_batch: bool,
    destinations: Vec<PathBuf>,
}

impl Unit {
    /// The lock this unit reads and rewrites, which is also the set of assets
    /// its stale pass may prune.
    pub(super) fn lock_path(&self) -> Result<PathBuf> {
        crate::lock::lock_path(self.scope, &self.cfg_dir)
    }
}

/// Load a config and resolve everything about it that needs no install, so a
/// config that cannot sync at all fails here, before a batch touches any unit.
pub(super) fn load_unit(config_path: &str, scope_override: Option<Scope>) -> Result<Unit> {
    let (cfg, cfg_dir, label) = load_config_any(config_path)?;
    let scope = resolve_scope(scope_override, Some(&cfg))?;
    let designated = crate::designated_config_path();
    let defaults_to_global =
        scope_defaults_to_global(config_path, designated.as_deref(), &cfg, scope_override);
    // Named because in a batch this aborts the run, and the bare message does
    // not say which of the configs lacks an agent
    let destinations = resolve_destinations(&cfg_dir, &cfg, scope)
        .map_err(|e| crate::error::err(format!("{label}: {e}")))?;
    Ok(Unit {
        cfg,
        cfg_dir,
        label,
        scope,
        defaults_to_global,
        in_batch: false,
        destinations,
    })
}

/// A finished sync of one unit, saved but not yet rendered.
pub(super) struct Synced {
    pub(super) report: Report,
    secrets_need_update: bool,
    elapsed: Duration,
}

/// Install, update and prune one unit's assets and save its lock and runtime
/// state. The lock is saved whenever this returns `Ok`, broken or failed
/// assets included. An `Err` from an asset leg or the audit gate saves the
/// lock first (`sync_assets`), so it records what the earlier legs installed
/// or pruned. An `Err` before the legs, such as an unreadable secrets file or
/// a refused default-scope prune, writes nothing. Runtime state is saved only
/// on `Ok`.
pub(super) fn sync_unit(unit: &Unit, opts: &SyncOptions<'_>, started: Instant) -> Result<Synced> {
    let animate = animations_enabled(opts.quiet, opts.as_json, opts.plain);
    let (cfg, cfg_dir, scope) = (&unit.cfg, &unit.cfg_dir, unit.scope);
    let destinations = &unit.destinations;
    let destination = destinations[0].clone();

    if opts.verbose >= 2 && !opts.quiet && !opts.as_json {
        emit_resolution_diag(&unit.label, scope, destinations, opts.plain);
    }

    let secrets = crate::secrets::SecretContext::from_config(
        cfg.secrets.as_ref(),
        cfg_dir,
        opts.allow_missing_secrets,
        opts.plain,
    )?;

    let mut ctx = SyncContext {
        cfg,
        cfg_dir,
        destinations,
        scope_root: scope_root(scope, cfg_dir)?,
        scope,
        dry_run: opts.dry_run,
        animate,
        plain: opts.plain,
        update: opts.update,
        update_only: opts.update_only.clone(),
        update_local: opts.update_local,
        locked: opts.locked,
        secrets,
    };

    if !opts.dry_run {
        if unit.defaults_to_global {
            refuse_default_scope_prune(&mut ctx, &unit.label, !unit.in_batch)?;
        }
        for d in destinations {
            fs::create_dir_all(d)?;
        }
    }

    let mut lock = load_lock(scope, cfg_dir)?;
    let mut state = lock.state();
    let mut runtime = load_runtime_state(scope, cfg_dir)?;
    let mut summary = Summary::default();
    let mut actions = Vec::new();

    let gate = gate::effective_threshold(cfg.audit_fail_on(), opts.audit, opts.no_audit).map(
        |threshold| {
            let fail_on_unverified = opts.fail_on_unverified || cfg.audit_fail_on_unverified();
            (threshold, fail_on_unverified)
        },
    );
    let (warnings, secrets_need_update, audit) = sync_assets(
        &ctx,
        gate,
        &mut lock,
        &mut state,
        &mut runtime,
        &mut summary,
        &mut actions,
    )?;

    let report = Report {
        run_id: format!("{}", now_unix()),
        config: unit.label.clone(),
        destination: destination.to_string_lossy().to_string(),
        dry_run: opts.dry_run,
        summary,
        actions,
        audit,
        warnings,
    };

    if !opts.dry_run {
        save_lock(&mut lock, scope, cfg_dir)?;
        runtime.last_run = Some(now_unix_str());
        runtime.save_report_json(&serde_json::to_string(&report)?);
        save_runtime_state(&runtime, scope, cfg_dir)?;
    }

    Ok(Synced {
        report,
        secrets_need_update,
        elapsed: started.elapsed(),
    })
}

/// The human report for one synced unit: tree, summary, warnings and tips.
pub(super) fn print_synced(synced: &Synced, opts: &SyncOptions<'_>) {
    let report = &synced.report;
    // stdout-gated like `list`/`clean`/`doctor`; `ctx.plain` stays on the
    // flag alone because it drives stderr spinner labels
    let report_plain = opts.plain || !crate::ui::color_stdout_enabled();
    print_resolution_header(report, report_plain);
    print_sync_tree(report, report_plain);
    print_sync_summary(
        report,
        report_plain,
        opts.verbose,
        synced.elapsed,
        opts.locked,
    );
    // Collected during the run so they never interleave with the spinner;
    // stderr may be piped while stdout is a terminal, so gate on stderr
    let warn_plain = opts.plain || !crate::ui::color_stderr_enabled();
    for w in &report.warnings {
        crate::ui::eprint_warn(w, warn_plain);
    }
    // A plain sync never re-resolves secrets for an unchanged server, so a
    // token rotated in env/credentials/op won't propagate until `--update`
    if synced.secrets_need_update {
        crate::ui::print_tip(
            "some synced MCP servers carry secrets; a plain sync won't re-resolve a \
             rotated secret; run `kst sync --update` to push changes",
            report_plain,
        );
    }
    if opts.dry_run {
        crate::ui::print_tip("run without `--dry-run` to apply", report_plain);
    }
}

/// Print the gate verdict and score the unit. Verdicts go to stderr after the
/// sync output, even under `--json`, where stdout already carries them.
pub(super) fn finish(report: &Report, plain: bool) -> Outcome {
    if let Some(gate) = &report.audit {
        // stderr may be piped while stdout is a terminal, so gate color on stderr
        gate::report(gate, plain || !crate::ui::color_stderr_enabled());
    }
    let gate_failed = report.audit.as_ref().is_some_and(|g| !g.passed);

    // A broken asset is a failure the caller should be able to gate on, same as
    // a hard `failed`: the sync ran, but the environment it produced is not the
    // one the config asked for. Returned rather than `process::exit`ed so the
    // single exit path in `app::run` stays single
    Outcome::from_failed(report.summary.failed > 0 || report.summary.broken > 0 || gate_failed)
}

/// Run every asset leg, then the audit gate when `gate` carries a threshold.
/// Returns the warnings, whether a synced MCP server carries secrets, and the
/// gate's verdict.
///
/// Each leg records an asset as it writes it, so on an error the lock is still
/// saved before the error propagates. Otherwise whatever the earlier legs
/// installed stays on disk unrecorded, and no later sync would prune it.
fn sync_assets(
    ctx: &SyncContext<'_>,
    gate: Option<(crate::audit::RiskLevel, bool)>,
    lock: &mut LockFile,
    state: &mut State,
    runtime: &mut RuntimeState,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
) -> Result<(Vec<String>, bool, Option<crate::model::AuditGate>)> {
    let synced = (|| {
        skills::sync_skills(
            ctx,
            &mut SyncMut {
                state,
                runtime,
                summary,
                actions,
            },
        )?;
        commands::sync_commands(ctx, lock, summary, actions)?;
        let mut warnings = agents::sync_agents(ctx, lock, summary, actions)?;
        instructions::sync_instructions(ctx, lock, summary, actions)?;
        let secrets_need_update = mcps::sync_mcps(ctx, lock, summary, actions)?;
        warnings.extend(plugins::sync_plugins(ctx, lock, summary, actions)?);
        Ok((warnings, secrets_need_update))
    })();
    if ctx.dry_run {
        return synced.map(|(warnings, secrets)| (warnings, secrets, None));
    }
    lock.apply_state(state);
    // The gate judges the files just written, so it runs before the report is
    // rendered or saved: `--json` and `doctor` then see its verdict, not a
    // report that says everything succeeded next to a non-zero exit. Dry runs
    // install nothing, so there is nothing new to judge
    let synced = synced.and_then(|(warnings, secrets)| {
        let audit = match gate {
            Some((threshold, fail_on_unverified)) => {
                Some(gate::enforce(ctx, lock, threshold, fail_on_unverified)?)
            }
            None => None,
        };
        Ok((warnings, secrets, audit))
    });
    if synced.is_err() {
        save_lock(lock, ctx.scope, ctx.cfg_dir)?;
    }
    synced
}

/// Refuse a sync whose global scope is only the default when it would remove
/// anything. Every config without `scope:` shares the global lock, so a
/// project's `kasetto.yaml` missing `scope: project` would otherwise uninstall
/// what the global config put there. A dry run of the same sync decides it,
/// before anything is written. `scope_flags` adds `--project`/`--global` to
/// the suggested fixes.
fn refuse_default_scope_prune(
    ctx: &mut SyncContext<'_>,
    cfg_label: &str,
    scope_flags: bool,
) -> Result<()> {
    let (dry_run, animate) = (ctx.dry_run, ctx.animate);
    (ctx.dry_run, ctx.animate) = (true, false);
    let mut actions = Vec::new();
    let planned = load_lock(ctx.scope, ctx.cfg_dir).and_then(|mut lock| {
        let mut state = lock.state();
        sync_assets(
            ctx,
            None,
            &mut lock,
            &mut state,
            &mut RuntimeState::default(),
            &mut Summary::default(),
            &mut actions,
        )
    });
    (ctx.dry_run, ctx.animate) = (dry_run, animate);
    planned?;
    let removed: Vec<String> = actions
        .into_iter()
        .filter(|a| a.status == "would_remove")
        .filter_map(|a| a.skill)
        .collect();
    if removed.is_empty() {
        return Ok(());
    }
    // A batch refuses the scope flags, so it is not told to pass them
    let (global_flag, project_flag) = if scope_flags {
        (" (or pass `--global`)", " (or pass `--project`)")
    } else {
        ("", "")
    };
    Err(crate::error::err(format!(
        "{cfg_label} sets no `scope:`, so it syncs the global install, and this sync would \
         remove {} {} there that it does not declare: {}. If this is your global config, add \
         `scope: global`{global_flag} and the sync goes ahead. If it belongs to a project, \
         add `scope: project`{project_flag} to install into the project instead",
        removed.len(),
        pluralize(removed.len(), "item", "items"),
        removed.join(", "),
    )))
}

/// `-vv` (and higher) diagnostic header printed before the sync proper:
/// resolved config path, scope, and each destination dir.
fn emit_resolution_diag(cfg_label: &str, scope: Scope, destinations: &[PathBuf], plain: bool) {
    let scope_str = match scope {
        Scope::Global => "global",
        Scope::Project => "project",
    };
    if plain {
        println!("config: {cfg_label}");
        println!("scope:  {scope_str}");
        for d in destinations {
            println!("dest:   {}", d.display());
        }
    } else {
        println!("{SECONDARY}config:{RESET} {cfg_label}");
        println!("{SECONDARY}scope: {RESET} {scope_str}");
        for d in destinations {
            println!("{SECONDARY}dest:  {RESET} {}", d.display());
        }
    }
    println!();
}

/// uv-style duration: sub-second → `Nms`, otherwise `N.Ns`.
fn format_elapsed(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", d.as_secs_f64())
    }
}

fn print_sync_summary(report: &Report, plain: bool, verbose: u8, elapsed: Duration, locked: bool) {
    let s = &report.summary;
    let dry = report.dry_run;
    let timing = format_elapsed(elapsed);

    let only_unchanged = s.installed == 0 && s.updated == 0 && s.removed == 0;
    let lines: Vec<(&str, usize, &str)> =
        if locked && only_unchanged && s.broken == 0 && s.failed == 0 {
            vec![("Audited", s.unchanged, SUCCESS)]
        } else {
            let mut v = vec![
                (
                    if dry { "Would install" } else { "Installed" },
                    s.installed,
                    SUCCESS,
                ),
                (
                    if dry { "Would update" } else { "Updated" },
                    s.updated,
                    ATTENTION,
                ),
                (
                    if dry { "Would remove" } else { "Removed" },
                    s.removed,
                    ERROR,
                ),
            ];
            v.retain(|(_, n, _)| *n > 0);
            if v.is_empty() && s.unchanged > 0 {
                v.push(("Unchanged", s.unchanged, SECONDARY));
            }
            v
        };

    for (i, (verb, count, color)) in lines.iter().enumerate() {
        let suffix = match (i, plain) {
            (0, true) => format!(" in {timing}"),
            (0, false) => format!(" {SECONDARY}in {timing}{RESET}"),
            _ => String::new(),
        };
        let lead = if plain {
            (*verb).to_string()
        } else {
            format!("{color}{ACCENT}{verb}{RESET}")
        };
        println!(
            "{lead} {count} {}{suffix}",
            pluralize(*count, "item", "items")
        );
    }

    if !(lines.is_empty() || locked && only_unchanged) {
        print_sync_chips(
            s.updated,
            s.installed,
            s.removed,
            s.unchanged,
            s.broken + s.failed,
            plain,
        );
    }

    if lines.is_empty() && s.broken == 0 && s.failed == 0 {
        let lead = if plain {
            "Nothing to sync".to_string()
        } else {
            format!("{SECONDARY}Nothing to sync{RESET}")
        };
        println!("{lead} (in {timing})");
    }

    print_failure_details(report, plain);

    if s.broken > 0 {
        crate::ui::eprint_warn(
            &format!(
                "{} {} broken",
                s.broken,
                pluralize(s.broken, "item", "items")
            ),
            plain,
        );
    }
    if s.failed > 0 {
        crate::ui::eprint_error(
            &format!(
                "{} {} failed",
                s.failed,
                pluralize(s.failed, "item", "items")
            ),
            plain,
        );
    }

    if verbose >= 1 {
        println!();
        for a in &report.actions {
            let glyph = action_glyph(&a.status, plain);
            let src = a.source.as_deref().unwrap_or("-");
            let skill = a.skill.as_deref().unwrap_or("-");
            if let Some(err) = &a.error {
                println!(" {} {} ({}): {}", glyph, skill, src, err);
            } else {
                println!(" {} {} ({})", glyph, skill, src);
            }
        }
    }
}

/// Name every asset that failed, one `error:` line each, above the aggregate
/// broken/failed counts. Emitted from here rather than at each push site so all
/// four asset kinds are covered by one path: previously only skills named the
/// asset, leaving a broken MCP or command visible only as a bare count.
fn print_failure_details(report: &Report, plain: bool) {
    for a in failed_actions(report) {
        crate::ui::eprint_fail(
            a.skill.as_deref(),
            a.source.as_deref().unwrap_or("-"),
            a.error.as_deref(),
            plain,
        );
    }
}

/// The action statuses that count as a failure worth naming. Split out from
/// [`print_failure_details`] so the set stays testable: a new failure status
/// added elsewhere must be listed here or it reaches the user as a bare count.
fn failed_actions(report: &Report) -> impl Iterator<Item = &Action> {
    report.actions.iter().filter(|a| {
        matches!(
            a.status.as_str(),
            "broken" | "source_error" | "locked_error"
        )
    })
}

/// `✓ Resolved N sources · M items` lead line, printed before the tree.
fn print_resolution_header(report: &Report, plain: bool) {
    let sources: std::collections::BTreeSet<&str> = report
        .actions
        .iter()
        .filter_map(|a| a.source.as_deref())
        .collect();
    let n_sources = sources.len();
    let n_items = report.actions.len();
    if n_sources == 0 {
        return;
    }
    let src_word = pluralize(n_sources, "source", "sources");
    let item_word = pluralize(n_items, "item", "items");
    if plain {
        println!("✓ Resolved {n_sources} {src_word} · {n_items} {item_word}");
    } else {
        println!(
            "{SUCCESS}✓{RESET} {SUCCESS}{ACCENT}Resolved{RESET} {n_sources} {src_word} {SECONDARY}· {n_items} {item_word}{RESET}"
        );
    }
    println!();
}

/// Source-grouped tree per design: each source gets a cyan header with a green
/// ✓ + item count, then `├─/└─` leaves with the action glyph + name + status
/// tail. Order: actions stay in the order the sync emitted them (already
/// grouped by source per the underlying sync flow).
fn print_sync_tree(report: &Report, plain: bool) {
    let mut groups: Vec<(String, Vec<&Action>)> = Vec::new();
    for a in &report.actions {
        let src = a.source.as_deref().unwrap_or("-");
        if let Some(g) = groups.iter_mut().find(|(k, _)| k == src) {
            g.1.push(a);
        } else {
            groups.push((src.to_owned(), vec![a]));
        }
    }

    for (source, items) in &groups {
        let repo = short_source(source);
        // Sync source headers have NO count per design (terminal.jsx runSync)
        print_source_header(&repo, None, Some(true), plain);
        for (i, a) in items.iter().enumerate() {
            let is_last = i == items.len() - 1;
            let name = a.skill.as_deref().unwrap_or("-");
            let detail = status_detail(&a.status, None, None, plain);
            print_status_leaf(is_last, &a.status, name, &detail, plain);
        }
    }
}

/// Whether `--update` re-resolves a source. Active when `--update` was passed
/// with no names, when `--update <name>...` includes one of this source's
/// desired asset names, or when `--update-local` was passed and `source` is a
/// local path. Shared across the skill, command, instruction, agent, MCP, and
/// plugin sync paths.
pub(super) fn update_active_for_source(
    ctx: &SyncContext<'_>,
    source: &str,
    desired: &[String],
) -> bool {
    if ctx.update_local && crate::source::is_local_source(source) {
        return true;
    }
    if !ctx.update {
        return false;
    }
    if ctx.update_only.is_empty() {
        return true;
    }
    desired.iter().any(|s| ctx.update_only.contains(s))
}

/// Whether a leg materializes `source` this run, given its own `fetch` verdict,
/// or the error `--locked` refuses it with. A local path is read from disk and
/// never fetched, so `--locked` always materializes it and the leg then holds
/// what it reads to the lock through [`locked_drift`].
pub(super) fn plan_materialize(
    ctx: &SyncContext<'_>,
    source: &str,
    fetch: bool,
) -> std::result::Result<bool, String> {
    if !ctx.locked {
        return Ok(fetch);
    }
    if crate::source::is_local_source(source) {
        return Ok(true);
    }
    if fetch {
        return Err(
            "lock requires a fetch to satisfy this source, but --locked forbids fetching".into(),
        );
    }
    Ok(false)
}

/// `--locked` check of a local source read from disk: every asset it yields
/// (`found`, name and content hash) must carry its locked hash, and every
/// `desired` name must still be there. Returns the error for the first
/// mismatch. A lost or gained asset counts as drift so the source fails
/// instead of having the lock pruned or extended.
pub(super) fn locked_drift(
    kind: &str,
    source: &str,
    desired: &[String],
    found: &[(String, String)],
    locked_hash: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let changed = |name: &str| {
        format!(
            "local source `{source}` changed since the lock ({kind} `{name}`); \
             run `kst lock`, or sync without --locked"
        )
    };
    for (name, hash) in found {
        match locked_hash(name) {
            None => {
                return Some(format!(
                    "--locked: {kind} `{name}` from `{source}` is not in the lock"
                ));
            }
            Some(locked) if locked != *hash => return Some(changed(name)),
            Some(_) => {}
        }
    }
    desired
        .iter()
        .find(|name| !found.iter().any(|(f, _)| f == *name))
        .map(|name| changed(name))
}

/// [`run`] for tests, minus the runtime-state write, which would land in the
/// real user cache dir. Returns the summary and every action. A test config
/// keeps to project scope, where no plugin target runs `codex`.
#[cfg(test)]
pub(crate) fn run_for_test(
    config: &Path,
    locked: bool,
    update_local: bool,
) -> Result<(Summary, Vec<Action>)> {
    let (cfg, cfg_dir, _) = load_config_any(&config.to_string_lossy())?;
    let scope = resolve_scope(None, Some(&cfg))?;
    let destinations = resolve_destinations(&cfg_dir, &cfg, scope)?;
    let ctx = SyncContext {
        cfg: &cfg,
        cfg_dir: &cfg_dir,
        destinations: &destinations,
        scope_root: scope_root(scope, &cfg_dir)?,
        scope,
        dry_run: false,
        animate: false,
        plain: true,
        update: false,
        update_only: Vec::new(),
        update_local,
        locked,
        secrets: crate::secrets::SecretContext::empty(),
    };
    let mut lock = load_lock(scope, &cfg_dir)?;
    let mut state = lock.state();
    let mut runtime = RuntimeState::default();
    let mut summary = Summary::default();
    let mut actions = Vec::new();
    sync_assets(
        &ctx,
        None,
        &mut lock,
        &mut state,
        &mut runtime,
        &mut summary,
        &mut actions,
    )?;
    save_lock(&mut lock, scope, &cfg_dir)?;
    Ok((summary, actions))
}

/// Per-row sync label. `show_source = true` appends ` <dim short-source>`
/// after the bold name; `false` shows only the name. Callers run-length-group
/// consecutive rows from the same source so the URL appears once per run.
pub(super) fn sync_label_with(name: &str, source: &str, plain: bool, show_source: bool) -> String {
    match (plain, show_source) {
        (true, true) => format!(" {name}  {source}"),
        (true, false) => format!(" {name}"),
        (false, true) => format!(
            " {ACCENT}{name}{RESET}  {SECONDARY}{}{RESET}",
            short_source(source)
        ),
        (false, false) => format!(" {ACCENT}{name}{RESET}"),
    }
}

pub(super) fn file_name_str(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(status: &str, skill: Option<&str>) -> Action {
        Action {
            source: Some("src".into()),
            skill: skill.map(Into::into),
            status: status.into(),
            error: Some("why".into()),
        }
    }

    fn report_with(actions: Vec<Action>) -> Report {
        Report {
            run_id: "0".into(),
            config: "cfg".into(),
            destination: "dest".into(),
            dry_run: false,
            summary: Summary::default(),
            actions,
            audit: None,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn locked_drift_flags_changed_lost_and_gained_assets() {
        let desired = vec!["a".to_string(), "b".to_string()];
        let found = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(n, h)| (n.to_string(), h.to_string()))
                .collect()
        };
        let locked = |n: &str| ["a", "b"].contains(&n).then(|| format!("h{n}"));
        let drift = |f: &[(&str, &str)]| locked_drift("skill", "./s", &desired, &found(f), locked);

        assert_eq!(drift(&[("a", "ha"), ("b", "hb")]), None);
        assert!(drift(&[("a", "ha"), ("b", "new")]).is_some_and(|e| e.contains("skill `b`")));
        assert!(drift(&[("a", "ha")]).is_some_and(|e| e.contains("changed since the lock")));
        assert!(
            drift(&[("a", "ha"), ("b", "hb"), ("c", "hc")])
                .is_some_and(|e| e.contains("`c` from `./s` is not in the lock"))
        );
    }

    /// Every failing asset gets named, whatever its kind. Regression guard for
    /// the bug where only skills printed a named line and a broken MCP or
    /// command surfaced as a bare "N items broken" count.
    #[test]
    fn failure_details_cover_every_failure_status() {
        let report = report_with(vec![
            action("broken", Some("a-skill")),
            action("source_error", None),
            action("locked_error", None),
            action("installed", Some("fine")),
            action("unchanged", Some("fine2")),
            action("removed", Some("fine3")),
        ]);
        let statuses: Vec<&str> = failed_actions(&report).map(|a| a.status.as_str()).collect();
        assert_eq!(statuses, ["broken", "source_error", "locked_error"]);
    }

    /// The `audit` key is always present so a JSON consumer can tell a gate
    /// that passed from one that never ran.
    #[test]
    fn report_json_carries_a_null_audit_when_the_gate_did_not_run() {
        let v = serde_json::to_value(report_with(Vec::new())).unwrap();
        assert!(v.as_object().unwrap().contains_key("audit"));
        assert!(v["audit"].is_null());
    }

    /// `warnings` is optional in the JSON report: absent when empty, so existing
    /// consumers see no change on a run that warned about nothing.
    #[test]
    fn report_json_omits_empty_warnings() {
        let mut report = report_with(Vec::new());
        let v = serde_json::to_value(&report).unwrap();
        assert!(!v.as_object().unwrap().contains_key("warnings"));
        let line = "agent `a` for .gemini/agents: dropped color";
        report.warnings.push(line.into());
        let v = serde_json::to_value(&report).unwrap();
        assert_eq!(v["warnings"][0], line);
    }

    /// A successful sync must not emit any failure line.
    #[test]
    fn failure_details_empty_when_nothing_failed() {
        let report = report_with(vec![
            action("installed", Some("a")),
            action("unchanged", Some("b")),
        ]);
        assert_eq!(failed_actions(&report).count(), 0);
    }

    #[test]
    fn a_skill_installed_before_a_later_leg_errors_is_pruned_once_dropped() {
        let root = crate::fsops::temp_dir("kasetto-sync-error-keeps-lock");
        let (pack, project) = (root.join("pack"), root.join("project"));
        fs::create_dir_all(pack.join("skills/kept")).unwrap();
        fs::write(pack.join("skills/kept/SKILL.md"), "# kept\n").unwrap();
        fs::create_dir_all(pack.join("mcps")).unwrap();
        fs::write(
            pack.join("mcps/echo.json"),
            r#"{"mcpServers": {"echo": {"command": "echo"}}}"#,
        )
        .unwrap();
        fs::create_dir_all(&project).unwrap();
        let config = project.join("kasetto.yaml");
        let mcps = format!("mcps:\n  - source: {}\n    mcps: \"*\"\n", pack.display());
        let head = "scope: project\nagent: claude-code\n";
        fs::write(
            &config,
            format!(
                "{head}skills:\n  - source: {}\n    skills: \"*\"\n{mcps}",
                pack.display()
            ),
        )
        .unwrap();
        fs::write(project.join(".mcp.json"), "{ not json").unwrap();

        assert!(run_for_test(&config, false, false).is_err());
        let installed = project.join(".claude/skills/kept");
        assert!(installed.join("SKILL.md").is_file());

        fs::write(project.join(".mcp.json"), "{}").unwrap();
        fs::write(&config, format!("{head}{mcps}")).unwrap();
        let (summary, actions) = run_for_test(&config, false, false).unwrap();
        assert_eq!(summary.removed, 1, "{actions:?}");
        assert!(!installed.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_vanished_local_source_keeps_what_it_installed() {
        let root = crate::fsops::temp_dir("kasetto-sync-vanished-source");
        let (pack, project) = (root.join("pack"), root.join("project"));
        for (file, body) in [
            ("skills/kept/SKILL.md", "# kept\n"),
            ("commands/tidy.md", "---\ndescription: tidy\n---\ntidy\n"),
            (
                "agents/reviewer.md",
                "---\nname: reviewer\ndescription: reviews\n---\nreview\n",
            ),
            (
                "instructions/style.md",
                "---\ndescription: style\n---\nstyle\n",
            ),
            (
                "mcps/echo.json",
                r#"{"mcpServers": {"echo": {"command": "echo"}}}"#,
            ),
        ] {
            let path = pack.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
        fs::create_dir_all(&project).unwrap();
        let config = project.join("kasetto.yaml");
        let mut yaml = "scope: project\nagent: claude-code\n".to_string();
        for kind in ["skills", "commands", "agents", "instructions", "mcps"] {
            yaml.push_str(&format!(
                "{kind}:\n  - source: {}\n    {kind}: \"*\"\n",
                pack.display()
            ));
        }
        fs::write(&config, yaml).unwrap();
        let (summary, actions) = run_for_test(&config, false, false).unwrap();
        assert_eq!(summary.installed, 5, "{actions:?}");
        let locked = |project: &Path| {
            let lock = load_lock(Scope::Project, project).unwrap();
            (lock.skills.len(), lock.assets.len())
        };
        assert_eq!(locked(&project), (1, 4));

        fs::rename(&pack, root.join("moved")).unwrap();
        let (summary, actions) = run_for_test(&config, false, true).unwrap();
        assert_eq!((summary.removed, summary.failed), (0, 5), "{actions:?}");
        assert!(project.join(".claude/skills/kept/SKILL.md").is_file());
        assert!(project.join(".claude/commands/tidy.md").is_file());
        assert_eq!(locked(&project), (1, 4));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_default_scope_sync_is_refused_only_when_it_would_remove_something() {
        let root = crate::fsops::temp_dir("kasetto-sync-default-scope");
        let (pack, project) = (root.join("pack"), root.join("project"));
        for name in ["kept", "dropped"] {
            fs::create_dir_all(pack.join(format!("skills/{name}"))).unwrap();
            fs::write(pack.join(format!("skills/{name}/SKILL.md")), "# skill\n").unwrap();
        }
        fs::create_dir_all(&project).unwrap();
        let config = project.join("kasetto.yaml");
        let write_config = |skills: &str| {
            let yaml = format!(
                "scope: project\nagent: claude-code\nskills:\n  - source: {}\n    skills: {skills}\n",
                pack.display()
            );
            fs::write(&config, yaml).unwrap();
        };
        write_config("[kept, dropped]");
        run_for_test(&config, false, false).unwrap();

        let refuse = |scope_flags: bool| {
            let (cfg, cfg_dir, label) = load_config_any(&config.to_string_lossy()).unwrap();
            let destinations = resolve_destinations(&cfg_dir, &cfg, Scope::Project).unwrap();
            let mut ctx = SyncContext {
                cfg: &cfg,
                cfg_dir: &cfg_dir,
                destinations: &destinations,
                scope_root: cfg_dir.clone(),
                scope: Scope::Project,
                dry_run: false,
                animate: false,
                plain: true,
                update: false,
                update_only: Vec::new(),
                update_local: false,
                locked: false,
                secrets: crate::secrets::SecretContext::empty(),
            };
            let refused = refuse_default_scope_prune(&mut ctx, &label, scope_flags);
            assert!(!ctx.dry_run, "the preflight restores the real run");
            refused.map_err(|e| e.to_string())
        };
        assert_eq!(refuse(true), Ok(()));
        write_config("[kept]");
        let error = refuse(true).unwrap_err();
        assert!(error.contains("remove 1 item there"), "{error}");
        assert!(error.contains(": dropped."), "{error}");
        let global_fix = error.find("`scope: global` (or pass `--global`)");
        let project_fix = error.find("`scope: project` (or pass `--project`)");
        assert!(global_fix.is_some() && project_fix.is_some(), "{error}");
        assert!(
            global_fix < project_fix,
            "the global fix comes first: {error}"
        );
        // A batch refuses those flags, so it is not told to pass them
        let error = refuse(false).unwrap_err();
        assert!(
            !error.contains("--global") && !error.contains("--project"),
            "{error}"
        );
        assert!(
            error.find("scope: global") < error.find("scope: project"),
            "{error}"
        );
        assert!(project.join(".claude/skills/dropped/SKILL.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
