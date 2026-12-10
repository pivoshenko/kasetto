//! Module that contains the `sync` leg that declares plugin marketplaces and
//! enables plugins in Claude Code and Copilot CLI settings, and installs them in
//! Codex through the `codex plugin` CLI.
//!
//! Three lock kinds back it. `plugin` records each plugin Kasetto enabled, with
//! every settings file it set the key in and Codex's `config.toml` when Kasetto
//! installed it there. `plugin-marketplace` records an `extraKnownMarketplaces`
//! entry Kasetto declared, with the settings files it declared it in; a
//! marketplace the user had already declared with the same source is used but
//! never recorded, so pruning cannot delete it. `codex-marketplace` does the same
//! for a marketplace Kasetto added to Codex.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::fsops::{now_unix, relativize_dest, resolve_dest, resolve_plugin_targets};
use crate::lock::{AssetEntry, LockFile};
use crate::model::{Action, PluginSourceSpec, PluginTarget, PluginsField, Summary};
use crate::plugins::codex::{
    self, CodexRunner, CodexSource, PluginState, RunError, SystemCodex, marketplace_args,
    parse_marketplace_added, plugin_cached, plugin_state,
};
use crate::plugins::{
    Marketplace, MarketplacePlugin, declared_source_hash, marketplace_source, plugin_enabled,
    plugin_id, plugin_value, read_marketplace, remove_locked, source_hash, write_plugins,
};
use crate::source::materialize_source;
use crate::ui::with_spinner_transient;

use super::{
    SyncContext, locked_drift, plan_materialize, sync_label_with, update_active_for_source,
};

const PLUGIN: &str = "plugin";
const MARKETPLACE: &str = "plugin-marketplace";
const CODEX_MARKETPLACE: &str = "codex-marketplace";

const CODEX_MISSING: &str = "codex not found on PATH; Codex plugins were not synced";

fn plugin_asset_id(source: &str, name: &str) -> String {
    format!("plugin::{source}::{name}")
}

fn marketplace_asset_id(source: &str) -> String {
    format!("plugin-marketplace::{source}")
}

fn codex_marketplace_asset_id(source: &str) -> String {
    format!("codex-marketplace::{source}")
}

/// Marketplace entry name, from a locked `plugin@marketplace` id.
fn marketplace_of(id: &str) -> &str {
    id.rsplit_once('@').map_or(id, |(_, m)| m)
}

fn plugin_of(id: &str) -> &str {
    id.rsplit_once('@').map_or(id, |(p, _)| p)
}

/// The Codex side of a run: its `config.toml` when Codex is a target, the runner
/// that shells out, and the warnings it collects for the report.
struct CodexLeg<'a> {
    config: Option<PathBuf>,
    runner: &'a dyn CodexRunner,
    /// Whether `codex` is on PATH, checked the first time a step needs it.
    available: Option<bool>,
    warnings: Vec<String>,
}

impl CodexLeg<'_> {
    fn usable(&mut self) -> bool {
        if self.available.is_none() {
            if self.runner.available() {
                self.available = Some(true);
            } else {
                self.mark_missing();
            }
        }
        self.available == Some(true)
    }

    /// Record that `codex` cannot run, with one warning per run.
    fn mark_missing(&mut self) {
        if self.available != Some(false) {
            self.available = Some(false);
            self.warn(CODEX_MISSING.into());
        }
    }

    /// A `codex` call against this run's Codex target, whose failure becomes a
    /// broken row.
    fn run(&self, args: &[&str]) -> std::result::Result<String, String> {
        let config = self
            .config
            .as_deref()
            .ok_or("no Codex target in this scope")?;
        self.runner.run(config, args).map_err(|e| e.to_string())
    }

    fn warn(&mut self, msg: String) {
        if !self.warnings.contains(&msg) {
            self.warnings.push(msg);
        }
    }
}

/// Declare marketplaces and enable plugins so every plugin target matches the
/// config, and prune what Kasetto set for plugins no longer configured. Returns
/// warnings for the report: Codex steps that were skipped rather than failed.
pub(super) fn sync_plugins(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
) -> Result<Vec<String>> {
    let targets = resolve_plugin_targets(ctx.cfg, ctx.scope, ctx.cfg_dir)?;
    let mut warnings = sync_with(ctx, &targets, &SystemCodex, lock, summary, actions)?;
    if ctx.scope == crate::model::Scope::Project
        && !ctx.cfg.plugins.is_empty()
        && ctx.cfg.agents().contains(&crate::model::Agent::Grok)
    {
        warnings.push("Grok plugin installs require global scope".into());
    }
    Ok(warnings)
}

fn sync_with(
    ctx: &SyncContext<'_>,
    targets: &[PluginTarget],
    runner: &dyn CodexRunner,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
) -> Result<Vec<String>> {
    let grok_home = targets.iter().find_map(|target| match target {
        PluginTarget::Grok { home } => Some(home.as_path()),
        _ => None,
    });
    let grok_only = grok_home.is_some() && targets.len() == 1;
    let grok_runner = grok_home.map(crate::plugins::grok::System);
    let broken_before = summary.broken;
    let mut grok = match grok_home.zip(grok_runner.as_ref()) {
        Some((home, runner)) if !ctx.dry_run && !ctx.locked => {
            match crate::plugins::grok::Session::open(home, runner) {
                Ok(session) => Some(session),
                // Broken, not failed: a failure would also hold back the prune
                // of every other agent's plugins
                Err(e) => {
                    broken(summary, actions, "grok", "plugin:grok", e.to_string());
                    None
                }
            }
        }
        _ => None,
    };
    let mut blocked_grok = HashSet::new();
    let mut codex = CodexLeg {
        config: targets.iter().find_map(|t| match t {
            PluginTarget::Codex { config } => Some(config.clone()),
            PluginTarget::Settings { .. } | PluginTarget::Grok { .. } => None,
        }),
        runner,
        available: None,
        warnings: Vec::new(),
    };

    if ctx.cfg.plugins.is_empty() {
        if let Some(grok) = &mut grok
            && let Err(e) = grok.prune(&HashSet::new(), true)
        {
            fail(summary, actions, "grok", "source_error", e.to_string());
        }
        remove_stale(ctx, lock, summary, actions, &HashSet::new(), &mut codex);
        return Ok(codex.warnings);
    }
    if grok_home.is_some() && ctx.locked {
        codex.warn("--locked skips Grok plugin changes".into());
    }
    if targets.is_empty() {
        return Ok(codex.warnings);
    }

    let mut desired_ids = HashSet::new();
    let mut cleanup_dirs: Vec<PathBuf> = Vec::new();
    let mut plans: Vec<Plan> = Vec::new();

    for (i, src) in ctx.cfg.plugins.iter().enumerate() {
        let desired_names = desired_plugin_names(src, lock);
        desired_ids.insert(marketplace_asset_id(&src.source));
        desired_ids.insert(codex_marketplace_asset_id(&src.source));
        // A source that cannot be read this run keeps the plugins it already has:
        // pruning them over a transient or unrelated upstream error would disable
        // what the user has working
        let protect = |ids: &mut HashSet<String>| {
            for n in &desired_names {
                ids.insert(plugin_asset_id(&src.source, n));
            }
        };

        if ctx.locked
            && let Err(msg) = locked_satisfiable(src, &desired_names, lock)
        {
            protect(&mut desired_ids);
            fail(summary, actions, &src.source, "locked_error", msg);
            continue;
        }

        let codex_source = match &codex.config {
            None => None,
            Some(_) => match marketplace_args(src, ctx.cfg_dir) {
                Ok(Some(s)) => Some(s),
                Ok(None) => {
                    codex.warn(format!(
                        "`{}`: Codex reads a marketplace only at the repository root, so a `sub-dir:` source is skipped for Codex",
                        src.source
                    ));
                    None
                }
                // `marketplace_source` below reports the same unparseable source
                Err(_) => None,
            },
        };

        let update_active = update_active_for_source(ctx, &src.source, &desired_names);
        let verify_grok = grok.as_ref().is_some_and(|session| {
            !grok_only
                && desired_names
                    .iter()
                    .any(|name| !session.owns(&plugin_asset_id(&src.source, name)))
        });
        let fetch = update_active || needs_fetch(src, &desired_names, lock) || verify_grok;
        let fetch = match plan_materialize(ctx, &src.source, fetch) {
            Ok(fetch) => fetch,
            Err(msg) => {
                protect(&mut desired_ids);
                fail(summary, actions, &src.source, "locked_error", msg);
                continue;
            }
        };

        let source = match marketplace_source(src, ctx.cfg_dir) {
            Ok(s) => s,
            Err(e) => {
                protect(&mut desired_ids);
                broken(summary, actions, &src.source, "plugin", e.to_string());
                continue;
            }
        };

        if !fetch {
            // Everything needed is in the lock, so drifted settings are repaired
            // without the network
            let ids: Vec<String> = desired_names
                .iter()
                .filter_map(|n| lock.assets.get(&plugin_asset_id(&src.source, n)))
                .map(|a| a.name.clone())
                .collect();
            let Some(mp_name) = ids.first().map(|id| marketplace_of(id).to_string()) else {
                continue;
            };
            for n in &desired_names {
                desired_ids.insert(plugin_asset_id(&src.source, n));
            }
            plans.push(Plan {
                source: src.source.clone(),
                marketplace: mp_name,
                source_value: source,
                revision: String::new(),
                plugins: ids.into_iter().map(|id| (id, None)).collect(),
                codex: codex_source,
                wildcard: matches!(src.plugins, PluginsField::Wildcard(_)),
            });
            continue;
        }

        let stage = std::env::temp_dir().join(format!("kasetto-plugin-{}-{}", now_unix(), i));
        let materialized = match materialize_source(&src.as_source_spec(), ctx.cfg_dir, &stage) {
            Ok(m) => m,
            Err(e) => {
                protect(&mut desired_ids);
                fail(summary, actions, &src.source, "source_error", e.to_string());
                continue;
            }
        };
        let root = materialized.source_root.clone();
        if let Some(d) = materialized.cleanup_dir {
            cleanup_dirs.push(d);
        }

        let read = if grok_only {
            crate::plugins::read_grok_marketplace
        } else {
            read_marketplace
        };
        let marketplace = match read(&root) {
            Ok(m) => m,
            Err(e) => {
                protect(&mut desired_ids);
                broken(summary, actions, &src.source, "plugin", e.to_string());
                continue;
            }
        };

        if grok_home.is_some() && !grok_only {
            let native_matches = crate::plugins::read_grok_marketplace(&root).is_ok_and(|native| {
                let hashes = |catalog: &Marketplace| {
                    select(src, catalog).ok().and_then(|(plugins, _)| {
                        plugins
                            .into_iter()
                            .map(|p| Some((p.name.clone(), p.hash(&root).ok()?)))
                            .collect::<Option<BTreeMap<_, _>>>()
                    })
                };
                hashes(&native).is_some_and(|native| Some(native) == hashes(&marketplace))
            });
            if !native_matches {
                blocked_grok.insert(src.source.clone());
                broken(
                    summary,
                    actions,
                    &src.source,
                    "plugin:grok",
                    "Grok and Claude marketplace catalogs select different plugin content".into(),
                );
            }
        }

        let (selected, missing) = match select(src, &marketplace) {
            Ok(s) => s,
            Err(why) => {
                protect(&mut desired_ids);
                broken(summary, actions, &src.source, "plugin", why);
                continue;
            }
        };
        for (name, why) in missing {
            desired_ids.insert(plugin_asset_id(&src.source, &name));
            broken(
                summary,
                actions,
                &src.source,
                &format!("plugin:{name}"),
                why,
            );
        }

        if ctx.locked
            && let Some(msg) = locked_drift(
                "plugin",
                &src.source,
                &desired_names,
                &selected
                    .iter()
                    .map(|p| (p.name.clone(), p.hash(&root).unwrap_or_default()))
                    .collect::<Vec<_>>(),
                |n| {
                    let entry = lock.assets.get(&plugin_asset_id(&src.source, n));
                    entry.filter(|a| a.kind == PLUGIN).map(|a| a.hash.clone())
                },
            )
        {
            protect(&mut desired_ids);
            fail(summary, actions, &src.source, "locked_error", msg);
            continue;
        }

        let mut plugins = Vec::new();
        for p in selected {
            desired_ids.insert(plugin_asset_id(&src.source, &p.name));
            match p.hash(&root) {
                Ok(h) => plugins.push((plugin_id(&p.name, &marketplace.name), Some(h))),
                Err(e) => broken(
                    summary,
                    actions,
                    &src.source,
                    &format!("plugin:{}", p.name),
                    e.to_string(),
                ),
            }
        }
        plans.push(Plan {
            source: src.source.clone(),
            marketplace: marketplace.name,
            source_value: source,
            revision: materialized.source_revision,
            plugins,
            codex: codex_source,
            wildcard: matches!(src.plugins, PluginsField::Wildcard(_)),
        });
    }

    // Prune before applying, like the other legs: a source that moved retires its
    // old ids while writing the same settings keys
    if summary.failed == 0 {
        remove_stale(ctx, lock, summary, actions, &desired_ids, &mut codex);
    }

    if let Some(grok) = &mut grok
        && summary.failed == 0
        && summary.broken == broken_before
        && let Err(e) = grok.prune(&desired_ids, false)
    {
        fail(summary, actions, "grok", "source_error", e.to_string());
    }

    for plan in &plans {
        if !grok_only {
            apply_plan(ctx, lock, summary, actions, targets, plan, &mut codex)?;
        }
        if blocked_grok.contains(&plan.source) {
            continue;
        }
        if let Some(grok) = &mut grok {
            let Some(spec) = ctx
                .cfg
                .plugins
                .iter()
                .find(|spec| spec.source == plan.source)
            else {
                continue;
            };
            for (name, hash) in &plan.plugins {
                let id = plugin_asset_id(&plan.source, plugin_of(name));
                let pinned = lock.assets.get(&id);
                let digest = hash
                    .as_deref()
                    .or_else(|| pinned.map(|a| a.hash.as_str()))
                    .unwrap_or_default();
                match grok.sync(spec, ctx.cfg_dir, &id, plugin_of(name), digest) {
                    Ok(status) => {
                        if grok_only && hash.is_some() {
                            lock.save_tracked_asset(
                                &id,
                                AssetEntry {
                                    kind: PLUGIN.into(),
                                    name: name.clone(),
                                    hash: digest.into(),
                                    source: plan.source.clone(),
                                    destination: String::new(),
                                    source_revision: plan.revision.clone(),
                                    has_secrets: false,
                                },
                            );
                        }
                        if grok_only || status != "unchanged" {
                            match status {
                                "installed" => summary.installed += 1,
                                "updated" => summary.updated += 1,
                                _ => summary.unchanged += 1,
                            }
                            actions.push(Action {
                                source: Some(plan.source.clone()),
                                skill: Some(format!("plugin:{name} (Grok)")),
                                status: status.into(),
                                error: None,
                            });
                        }
                    }
                    Err(e) => broken(
                        summary,
                        actions,
                        &plan.source,
                        &format!("plugin:{name} (Grok)"),
                        e.to_string(),
                    ),
                }
            }
        } else if grok_only && ctx.dry_run && !ctx.locked {
            for (name, _) in &plan.plugins {
                actions.push(Action {
                    source: Some(plan.source.clone()),
                    skill: Some(format!("plugin:{name} (Grok)")),
                    status: "would_install".into(),
                    error: None,
                });
                summary.installed += 1;
            }
        }
    }
    if let Some(grok) = &mut grok
        && summary.failed == 0
        && summary.broken == broken_before
        && let Err(e) = grok.prune(&desired_ids, true)
    {
        fail(summary, actions, "grok", "source_error", e.to_string());
    }
    for d in cleanup_dirs {
        let _ = fs::remove_dir_all(d);
    }
    Ok(codex.warnings)
}

/// Each plugin the config names that a marketplace does not have, with why.
type Missing = Vec<(String, String)>;

/// The plugins `src` selects from `marketplace`, and the ones it names that
/// `marketplace` lacks. `Err` means the `plugins:` value itself is invalid.
fn select<'m>(
    src: &PluginSourceSpec,
    marketplace: &'m Marketplace,
) -> std::result::Result<(Vec<&'m MarketplacePlugin>, Missing), String> {
    let names = match &src.plugins {
        PluginsField::Wildcard(s) if s == "*" => {
            return Ok((marketplace.plugins.iter().collect(), Vec::new()));
        }
        PluginsField::Wildcard(s) => {
            return Err(format!(
                "invalid plugins value \"{s}\": expected \"*\" or a list"
            ));
        }
        PluginsField::List(names) => names,
    };
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        match marketplace.plugins.iter().find(|p| &p.name == name) {
            Some(p) => found.push(p),
            None => {
                let why = if marketplace.invalid.contains(name) {
                    format!(
                        "plugin name `{name}` in marketplace `{}` is not a valid plugin id",
                        marketplace.name
                    )
                } else {
                    let known: Vec<&str> = marketplace
                        .plugins
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect();
                    format!(
                        "plugin `{name}` is not in marketplace `{}` (it has: {})",
                        marketplace.name,
                        known.join(", ")
                    )
                };
                missing.push((name.clone(), why));
            }
        }
    }
    Ok((found, missing))
}

/// The `plugin` entries `kst lock` pins for `src` from its fetched tree at
/// `root`, without touching a settings file or running `codex`.
///
/// An entry the lock already holds is also what a sync judges key ownership and
/// Codex's install by, so only its hash and revision move, and a moved hash on a
/// plugin Kasetto installed in Codex is cleared, so the next sync refetches and
/// reinstalls it there. A new entry claims no settings file: the sync records
/// the ones it sets the key in, never one the user set first.
pub(crate) fn lock_entries(
    src: &PluginSourceSpec,
    root: &Path,
    source_revision: &str,
    targets: &[PluginTarget],
    scope_root: &Path,
    prev: &BTreeMap<String, AssetEntry>,
) -> Result<Vec<(String, AssetEntry)>> {
    let failed = |why: String| crate::error::err(format!("{}: {why}", src.source));
    let marketplace = if matches!(targets, [PluginTarget::Grok { .. }]) {
        crate::plugins::read_grok_marketplace(root)?
    } else {
        read_marketplace(root)?
    };
    let (selected, missing) = select(src, &marketplace).map_err(failed)?;
    if let Some((_, why)) = missing.into_iter().next() {
        return Err(failed(why));
    }
    let codex = targets.iter().find_map(|t| match t {
        PluginTarget::Codex { config } => Some(config),
        PluginTarget::Settings { .. } | PluginTarget::Grok { .. } => None,
    });
    selected
        .into_iter()
        .map(|p| {
            let id = plugin_asset_id(&src.source, &p.name);
            let hash = p.hash(root)?;
            let entry = match prev.get(&id).filter(|a| a.kind == PLUGIN) {
                Some(a) => {
                    let in_codex =
                        codex.is_some_and(|c| dests_of(a, scope_root).iter().any(|d| d == c));
                    AssetEntry {
                        hash: if in_codex && a.hash != hash {
                            String::new()
                        } else {
                            hash
                        },
                        source_revision: source_revision.to_string(),
                        ..a.clone()
                    }
                }
                None => AssetEntry {
                    kind: PLUGIN.into(),
                    name: plugin_id(&p.name, &marketplace.name),
                    hash,
                    source: src.source.clone(),
                    destination: String::new(),
                    source_revision: source_revision.to_string(),
                    has_secrets: false,
                },
            };
            Ok((id, entry))
        })
        .collect()
}

/// One source's resolved marketplace and the plugins to enable from it. A
/// plugin's hash is `None` on the no-fetch path, where the lock already has it.
struct Plan {
    source: String,
    marketplace: String,
    source_value: serde_json::Value,
    revision: String,
    plugins: Vec<(String, Option<String>)>,
    /// How Codex adds this marketplace; `None` when Codex is not a target or
    /// cannot read this source.
    codex: Option<CodexSource>,
    /// The plugins came from `plugins: "*"`, so one Codex cannot load is skipped
    /// for Codex with a warning; a plugin named in the config is broken instead.
    wildcard: bool,
}

/// What a plugin needs from Codex this run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CodexStep {
    /// Codex is not a plugin target.
    Off,
    /// Installed and current, by Kasetto or by hand.
    Satisfied,
    /// Needs `codex plugin add`.
    Install,
    /// Needs work this run cannot do; a warning says why.
    Skipped,
}

/// One plugin's planned writes: the settings files its key goes into, and what
/// Codex needs.
struct PluginWrite<'p> {
    id: &'p String,
    hash: &'p Option<String>,
    settings: Vec<&'p PluginTarget>,
    codex: CodexStep,
    /// The lock already records Kasetto's Codex install of this plugin.
    codex_owned: bool,
    /// New upstream content since the lock, or a plugin new to the lock.
    hash_changed: bool,
    existed: bool,
    /// The settings targets, content hash and lock name all match the lock.
    settings_current: bool,
}

impl PluginWrite<'_> {
    fn status(&self, dry_run: bool) -> &'static str {
        let current = self.settings_current && self.codex != CodexStep::Install;
        match (self.existed, current, dry_run) {
            (true, true, _) => "unchanged",
            (true, false, false) => "updated",
            (true, false, true) => "would_update",
            (false, _, false) => "installed",
            (false, _, true) => "would_install",
        }
    }
}

/// Handle a plugin Codex's copy of the marketplace cannot load. A wildcard entry
/// is collected for the source's warning; one named in the config is broken for
/// Codex while `codex` is on PATH, and stays enabled in the settings targets.
/// Returns whether it was reported broken.
fn codex_cannot_load<'p>(
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    plan: &Plan,
    id: &'p str,
    skipped: &mut Vec<&'p str>,
    codex: &mut CodexLeg<'_>,
) -> bool {
    if plan.wildcard {
        skipped.push(plugin_of(id));
        return false;
    }
    if !codex.usable() {
        return false;
    }
    broken(
        summary,
        actions,
        &plan.source,
        &format!("plugin:{id}"),
        format!(
            "plugin `{}` in marketplace `{}` has a source Codex cannot load (only local, url, git-subdir and npm)",
            plugin_of(id),
            plan.marketplace
        ),
    );
    true
}

fn warn_codex_skipped(codex: &mut CodexLeg<'_>, plan: &Plan, skipped: &[&str]) {
    if skipped.is_empty() {
        return;
    }
    codex.warn(format!(
        "`{}`: Codex cannot load {} (only local, url, git-subdir and npm plugin sources), so {} skipped for Codex",
        plan.source,
        skipped.join(", "),
        if skipped.len() == 1 { "it is" } else { "they are" }
    ));
}

/// The `codex-marketplace` entry Kasetto recorded for a source, while Codex's
/// table still hashes to it.
struct OwnedCodexMarketplace {
    name: String,
    /// Re-added under the plan's name and ref: upstream renamed the marketplace,
    /// or the configured ref moved, which Codex treats as a different source.
    repoint: bool,
}

fn owned_codex_marketplace(
    lock: &LockFile,
    plan: &Plan,
    config: &Path,
) -> Result<Option<OwnedCodexMarketplace>> {
    let Some(entry) = lock
        .assets
        .get(&codex_marketplace_asset_id(&plan.source))
        .filter(|a| a.kind == CODEX_MARKETPLACE)
    else {
        return Ok(None);
    };
    let Some(table) = codex::marketplace_table(config, &entry.name)? else {
        return Ok(None);
    };
    if table.hash() != entry.hash {
        return Ok(None);
    }
    let want_ref = plan.codex.as_ref().and_then(|c| c.git_ref.clone());
    Ok(Some(OwnedCodexMarketplace {
        name: entry.name.clone(),
        repoint: entry.name != plan.marketplace || table.git_ref != want_ref,
    }))
}

fn apply_plan(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    targets: &[PluginTarget],
    plan: &Plan,
    codex: &mut CodexLeg<'_>,
) -> Result<()> {
    let new_hash = source_hash(&plan.source_value);
    let rel = |p: &Path| relativize_dest(p, &ctx.scope_root);
    let targets: Vec<&PluginTarget> = targets
        .iter()
        .filter(|t| matches!(t, PluginTarget::Settings { .. }))
        .collect();
    // Codex acts on this plan only when its source maps to a `marketplace add`
    let codex_config = codex.config.clone().filter(|_| plan.codex.is_some());

    // Every target is read before anything is written. An unreadable settings
    // file marks this source broken rather than aborting the run, so the lock
    // still saves what the other legs installed
    let mut declared: Vec<Option<String>> = Vec::with_capacity(targets.len());
    for t in &targets {
        match declared_source_hash(t.path(), &plan.marketplace) {
            Ok(h) => declared.push(h),
            Err(e) => {
                broken_all(
                    summary,
                    actions,
                    plan,
                    format!("cannot read {}: {e}", rel(t.path())),
                );
                return Ok(());
            }
        }
    }
    // An installed plugin whose marketplace Codex no longer has (removed by hand,
    // or by a re-point whose add then failed) is reinstalled, which re-adds it.
    // What Codex cannot load is read from its own copy of the marketplace, with
    // no `codex` call; a copy about to be re-pointed is read after the re-add
    let (owned_mp, marketplace_added, unloadable) = match &codex_config {
        Some(c) => match owned_codex_marketplace(lock, plan, c).and_then(|m| {
            let added = codex::marketplace_table(c, &plan.marketplace)?.is_some();
            let unloadable = if m.as_ref().is_some_and(|m| m.repoint) {
                HashSet::new()
            } else {
                codex::unloadable_plugins(c, &plan.marketplace)?
            };
            Ok((m, added, unloadable))
        }) {
            Ok(m) => m,
            Err(e) => {
                broken_all(
                    summary,
                    actions,
                    plan,
                    format!("cannot read {}: {e}", rel(c)),
                );
                return Ok(());
            }
        },
        None => (None, true, HashSet::new()),
    };

    // Decide per settings file whether Kasetto declares the marketplace there.
    // An entry Kasetto wrote is updated; one the user wrote with the same source
    // is used as is; one with a different source is never overwritten. Ownership
    // also covers an entry this marketplace name left under a source no longer
    // configured, so a source move is not mistaken for a hand-declared entry in a
    // dry run, before the old id has been pruned; another configured source's
    // entry is still never taken over
    let mut declare_in: Vec<&PluginTarget> = Vec::new();
    for (t, declared) in targets.iter().zip(&declared) {
        let ours = declared.as_ref().is_some_and(|h| {
            lock.assets.values().any(|a| {
                a.kind == MARKETPLACE
                    && a.name == plan.marketplace
                    && (a.source == plan.source
                        || !ctx.cfg.plugins.iter().any(|p| p.source == a.source))
                    && &a.hash == h
                    && dests_of(a, &ctx.scope_root).iter().any(|p| p == t.path())
            })
        });
        match declared {
            None => declare_in.push(*t),
            _ if ours => declare_in.push(*t),
            Some(h) if *h == new_hash => {}
            Some(_) => {
                broken_all(
                    summary,
                    actions,
                    plan,
                    format!(
                        "marketplace `{}` is already declared in {} with a different source; Kasetto does not overwrite it",
                        plan.marketplace,
                        rel(t.path())
                    ),
                );
                return Ok(());
            }
        }
    }

    // Per plugin, the settings files Kasetto writes its key into. A key the user
    // set before Kasetto owned it is left alone, like a hand-declared marketplace:
    // a `true` is used as is, and a `false` is never flipped. Codex gets the same
    // treatment for a plugin the user installed or turned off there
    let mut writes: Vec<PluginWrite<'_>> = Vec::new();
    let mut locked_skipped: Vec<&str> = Vec::new();
    let mut codex_skipped: Vec<&str> = Vec::new();
    let mut refused: HashSet<&String> = HashSet::new();
    'plugins: for (id, hash) in &plan.plugins {
        let asset_id = plugin_asset_id(&plan.source, plugin_of(id));
        let existing = lock.assets.get(&asset_id).filter(|a| a.kind == PLUGIN);
        let owned_paths = existing
            .filter(|a| &a.name == id)
            .map(|a| dests_of(a, &ctx.scope_root))
            .unwrap_or_default();
        let mut write_to = Vec::new();
        for t in &targets {
            match plugin_value(t.path(), id) {
                Err(e) => {
                    broken(
                        summary,
                        actions,
                        &plan.source,
                        &format!("plugin:{id}"),
                        format!("cannot read {}: {e}", rel(t.path())),
                    );
                    continue 'plugins;
                }
                Ok(Some(v)) if !owned_paths.iter().any(|p| p == t.path()) => {
                    if v != serde_json::Value::Bool(true) {
                        broken(
                            summary,
                            actions,
                            &plan.source,
                            &format!("plugin:{id}"),
                            format!(
                                "`{id}` is turned off by hand in {}; Kasetto does not override it",
                                rel(t.path())
                            ),
                        );
                        continue 'plugins;
                    }
                }
                Ok(_) => write_to.push(*t),
            }
        }

        let hash_ok = match hash {
            Some(h) => existing.is_some_and(|a| &a.hash == h),
            None => true,
        };
        let hash_changed = matches!(hash, Some(h) if existing.is_none_or(|a| &a.hash != h));
        let locked_hash_moved = matches!(hash, Some(h) if existing.is_some_and(|a| &a.hash != h));
        let codex_owned = codex
            .config
            .as_ref()
            .is_some_and(|c| owned_paths.iter().any(|p| p == c));
        let codex_step = match &codex_config {
            None if codex.config.is_some() => CodexStep::Skipped,
            None => CodexStep::Off,
            Some(c) => match plugin_state(c, id) {
                Err(e) => {
                    broken(
                        summary,
                        actions,
                        &plan.source,
                        &format!("plugin:{id}"),
                        format!("cannot read {}: {e}", rel(c)),
                    );
                    continue 'plugins;
                }
                Ok(PluginState::Disabled) if !codex_owned => {
                    broken(
                        summary,
                        actions,
                        &plan.source,
                        &format!("plugin:{id}"),
                        format!(
                            "`{id}` is turned off by hand in {}; Kasetto does not override it",
                            rel(c)
                        ),
                    );
                    continue 'plugins;
                }
                // Installed by hand: used as is, never recorded, never removed
                Ok(PluginState::Enabled) if !codex_owned => CodexStep::Satisfied,
                Ok(state) => {
                    let repoint = owned_mp.as_ref().is_some_and(|m| m.repoint);
                    if state == PluginState::Enabled
                        && plugin_cached(c, id)
                        && hash_ok
                        && marketplace_added
                        && !repoint
                    {
                        CodexStep::Satisfied
                    } else if ctx.locked {
                        // `marketplace add` and `plugin add` can reach the network
                        locked_skipped.push(plugin_of(id));
                        CodexStep::Skipped
                    } else if !locked_hash_moved && unloadable.contains(plugin_of(id)) {
                        // New content for a locked plugin goes through the install
                        // instead, so the copy is read again after `marketplace add`,
                        // and after `marketplace upgrade` for a git marketplace
                        // Kasetto added
                        if codex_cannot_load(summary, actions, plan, id, &mut codex_skipped, codex)
                        {
                            refused.insert(id);
                        }
                        CodexStep::Skipped
                    } else if codex.usable() {
                        CodexStep::Install
                    } else {
                        CodexStep::Skipped
                    }
                }
            },
        };
        // With Codex the only target, a plugin it skipped has nothing to report
        if targets.is_empty() && codex_step == CodexStep::Skipped {
            continue 'plugins;
        }

        let settings_ok = targets.iter().all(|t| plugin_enabled(t.path(), id))
            && declare_in.iter().all(|t| {
                declared_source_hash(t.path(), &plan.marketplace)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(new_hash.as_str())
            });
        let name_ok = existing.is_some_and(|a| &a.name == id);
        writes.push(PluginWrite {
            id,
            hash,
            settings: write_to,
            codex: codex_step,
            codex_owned,
            hash_changed,
            existed: existing.is_some(),
            settings_current: settings_ok && hash_ok && name_ok,
        });
    }
    warn_codex_skipped(codex, plan, &codex_skipped);
    if !locked_skipped.is_empty() {
        codex.warn(format!(
            "`{}`: --locked skips Codex installs, which can need the network ({})",
            plan.source,
            locked_skipped.join(", ")
        ));
    }

    let changed = writes.iter().any(|w| w.status(ctx.dry_run) != "unchanged");
    if ctx.dry_run || !changed {
        return push_rows(ctx, summary, actions, plan, &writes, &refused);
    }

    // An upstream rename leaves keys under names this plan no longer writes.
    // They are retired while the lock still records that Kasetto set them
    let owned_marketplace = lock
        .assets
        .get(&marketplace_asset_id(&plan.source))
        .filter(|a| a.kind == MARKETPLACE)
        .cloned();
    let mut retire: Vec<(PathBuf, &str, String, String)> = Vec::new();
    if let Some(m) = owned_marketplace
        .as_ref()
        .filter(|m| m.name != plan.marketplace)
    {
        for p in dests_of(m, &ctx.scope_root) {
            retire.push((p, MARKETPLACE, m.name.clone(), m.hash.clone()));
        }
    }
    for w in &writes {
        let asset_id = plugin_asset_id(&plan.source, plugin_of(w.id));
        if let Some(prev) = lock
            .assets
            .get(&asset_id)
            .filter(|a| a.kind == PLUGIN && &a.name != w.id)
        {
            for p in dests_of(prev, &ctx.scope_root) {
                retire.push((p, PLUGIN, prev.name.clone(), String::new()));
            }
        }
    }
    for (path, kind, name, hash) in &retire {
        match remove_locked(kind, path, name, hash, codex.runner) {
            Ok(()) => {}
            Err(RunError::Missing) => codex.mark_missing(),
            Err(RunError::Failed(e)) => {
                broken_all(
                    summary,
                    actions,
                    plan,
                    format!("cannot edit {}: {e}", rel(path)),
                );
                return Ok(());
            }
        }
    }

    for t in &targets {
        let declare = declare_in.iter().any(|d| d.path() == t.path());
        let ids: Vec<String> = writes
            .iter()
            .filter(|w| w.settings.iter().any(|s| s.path() == t.path()))
            .map(|w| w.id.clone())
            .collect();
        if !declare && ids.is_empty() {
            continue;
        }
        if let Err(e) = write_plugins(
            t.path(),
            &plan.marketplace,
            &plan.source_value,
            declare,
            &ids,
        ) {
            broken_all(
                summary,
                actions,
                plan,
                format!("cannot edit {}: {e}", rel(t.path())),
            );
            return Ok(());
        }
    }

    // Codex: point its marketplace at the configured source, then install what
    // its copy of the marketplace can load
    let mut codex_done: HashSet<&String> = HashSet::new();
    let mut codex_failed: HashSet<&String> = HashSet::new();
    let mut codex_skipped: Vec<&str> = Vec::new();
    let install: Vec<&String> = writes
        .iter()
        .filter(|w| w.codex == CodexStep::Install)
        .map(|w| w.id)
        .collect();
    if !install.is_empty() {
        let upgrade = writes
            .iter()
            .any(|w| w.codex == CodexStep::Install && w.hash_changed);
        let ensured = codex_marketplace(ctx, lock, plan, owned_mp.as_ref(), upgrade, codex)
            .and_then(|()| match &codex_config {
                Some(c) => {
                    codex::unloadable_plugins(c, &plan.marketplace).map_err(|e| e.to_string())
                }
                None => Ok(HashSet::new()),
            });
        match ensured {
            Err(msg) => {
                for id in &install {
                    codex_failed.insert(id);
                    broken(
                        summary,
                        actions,
                        &plan.source,
                        &format!("plugin:{id}"),
                        msg.clone(),
                    );
                }
            }
            Ok(unloadable) => {
                for id in &install {
                    if unloadable.contains(plugin_of(id)) {
                        if codex_cannot_load(summary, actions, plan, id, &mut codex_skipped, codex)
                        {
                            refused.insert(id);
                        }
                        if let Some(w) = writes.iter_mut().find(|w| w.id == *id) {
                            w.codex = CodexStep::Skipped;
                        }
                        continue;
                    }
                    match codex.run(&["plugin", "add", id, "--json"]) {
                        Ok(_) => {
                            codex_done.insert(id);
                        }
                        Err(msg) => {
                            codex_failed.insert(id);
                            broken(summary, actions, &plan.source, &format!("plugin:{id}"), msg);
                        }
                    }
                }
            }
        }
        warn_codex_skipped(codex, plan, &codex_skipped);
        // With Codex the only target, a plugin it skipped has nothing to report
        if targets.is_empty() {
            writes.retain(|w| w.codex != CodexStep::Skipped);
        }
    }
    let no_row: HashSet<&String> = codex_failed.union(&refused).copied().collect();
    push_rows(ctx, summary, actions, plan, &writes, &no_row)?;

    for w in &writes {
        let mut paths: Vec<&Path> = w.settings.iter().map(|t| t.path()).collect();
        // A Codex install the lock already records survives a run that skipped
        // or failed Codex, so it is still pruned later
        if let Some(c) = &codex.config
            && (codex_done.contains(w.id) || w.codex_owned)
        {
            paths.push(c);
        }
        if paths.is_empty() && codex_failed.contains(w.id) {
            continue;
        }
        let asset_id = plugin_asset_id(&plan.source, plugin_of(w.id));
        let previous = lock.assets.get(&asset_id).cloned();
        // A failed Codex install keeps the locked hash and revision, so the next
        // run still sees the content Codex is missing and retries
        let retry = previous.as_ref().filter(|_| codex_failed.contains(w.id));
        let hash = match retry {
            Some(p) => p.hash.clone(),
            None => w
                .hash
                .clone()
                .or_else(|| previous.as_ref().map(|a| a.hash.clone()))
                .unwrap_or_default(),
        };
        let revision = if let Some(p) = retry {
            p.source_revision.clone()
        } else if plan.revision.is_empty() {
            previous.map(|a| a.source_revision).unwrap_or_default()
        } else {
            plan.revision.clone()
        };
        lock.save_tracked_asset(
            &asset_id,
            AssetEntry {
                kind: PLUGIN.into(),
                name: w.id.clone(),
                hash,
                source: plan.source.clone(),
                destination: paths.iter().map(|p| rel(p)).collect::<Vec<_>>().join(","),
                source_revision: revision,
                has_secrets: false,
            },
        );
    }
    if declare_in.is_empty() {
        if owned_marketplace.is_some_and(|m| m.name != plan.marketplace) {
            lock.remove_tracked_asset(&marketplace_asset_id(&plan.source));
        }
    } else {
        let revision = if plan.revision.is_empty() {
            owned_marketplace
                .map(|m| m.source_revision)
                .unwrap_or_default()
        } else {
            plan.revision.clone()
        };
        lock.save_tracked_asset(
            &marketplace_asset_id(&plan.source),
            AssetEntry {
                kind: MARKETPLACE.into(),
                name: plan.marketplace.clone(),
                hash: new_hash,
                source: plan.source.clone(),
                destination: declare_in
                    .iter()
                    .map(|t| rel(t.path()))
                    .collect::<Vec<_>>()
                    .join(","),
                source_revision: revision,
                has_secrets: false,
            },
        );
    }
    Ok(())
}

/// Report one row per plugin. A plugin whose Codex step failed or was refused
/// already has its broken row.
fn push_rows(
    ctx: &SyncContext<'_>,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    plan: &Plan,
    writes: &[PluginWrite<'_>],
    failed: &HashSet<&String>,
) -> Result<()> {
    let mut first_in_run = true;
    for w in writes.iter().filter(|w| !failed.contains(w.id)) {
        let (id, status) = (w.id, w.status(ctx.dry_run));
        let label = sync_label_with(id, &plan.source, ctx.plain, first_in_run);
        first_in_run = false;
        with_spinner_transient(ctx.animate, ctx.plain, &label, || {
            match status {
                "unchanged" => summary.unchanged += 1,
                "updated" | "would_update" => summary.updated += 1,
                _ => summary.installed += 1,
            }
            actions.push(Action {
                source: Some(plan.source.clone()),
                skill: Some(format!("plugin:{id}")),
                status: status.into(),
                error: None,
            });
            Ok(())
        })?;
    }
    Ok(())
}

/// Make Codex's marketplace for a plan point at the configured source, and
/// record it in the lock when Kasetto is the one that added it. The record is
/// saved straight after the add, so a later failed `plugin add` cannot leave a
/// marketplace Kasetto added but never owns.
fn codex_marketplace(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    plan: &Plan,
    owned: Option<&OwnedCodexMarketplace>,
    upgrade: bool,
    codex: &CodexLeg<'_>,
) -> std::result::Result<(), String> {
    let (Some(src), Some(config)) = (&plan.codex, &codex.config) else {
        return Ok(());
    };
    let id = codex_marketplace_asset_id(&plan.source);
    if let Some(m) = owned.filter(|m| m.repoint) {
        codex.run(&["plugin", "marketplace", "remove", &m.name])?;
        lock.remove_tracked_asset(&id);
    }
    let mut args = vec!["plugin", "marketplace", "add"];
    args.extend(src.args.iter().map(String::as_str));
    args.push("--json");
    let added = parse_marketplace_added(&codex.run(&args)?).map_err(|e| e.to_string())?;
    if added.marketplace_name != plan.marketplace {
        // Not what the config asked for, so a marketplace Kasetto just added comes back out
        if !added.already_added {
            let _ = codex.run(&["plugin", "marketplace", "remove", &added.marketplace_name]);
        }
        return Err(format!(
            "Codex reads this source's marketplace as `{}`, not `{}` (it reads .agents/plugins/marketplace.json first); Kasetto installs nothing in Codex from it",
            added.marketplace_name, plan.marketplace
        ));
    }
    if !added.already_added {
        let table = codex::marketplace_table(config, &plan.marketplace)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!(
                    "Codex did not record marketplace `{}` in {}",
                    plan.marketplace,
                    config.display()
                )
            })?;
        lock.save_tracked_asset(
            &id,
            AssetEntry {
                kind: CODEX_MARKETPLACE.into(),
                name: plan.marketplace.clone(),
                hash: table.hash(),
                source: plan.source.clone(),
                destination: relativize_dest(config, &ctx.scope_root),
                source_revision: plan.revision.clone(),
                has_secrets: false,
            },
        );
    } else if upgrade && src.git && owned.is_some() {
        codex.run(&["plugin", "marketplace", "upgrade", &plan.marketplace])?;
    }
    Ok(())
}

/// The settings files a lock entry records, resolved against the scope root.
fn dests_of(a: &AssetEntry, scope_root: &Path) -> Vec<PathBuf> {
    a.destination
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|p| resolve_dest(p, scope_root))
        .collect()
}

/// Mark every plugin of a plan broken with one reason.
fn broken_all(summary: &mut Summary, actions: &mut Vec<Action>, plan: &Plan, msg: String) {
    for (id, _) in &plan.plugins {
        broken(
            summary,
            actions,
            &plan.source,
            &format!("plugin:{id}"),
            msg.clone(),
        );
    }
}

fn fail(summary: &mut Summary, actions: &mut Vec<Action>, source: &str, status: &str, msg: String) {
    summary.failed += 1;
    actions.push(Action {
        source: Some(source.to_string()),
        skill: None,
        status: status.into(),
        error: Some(msg),
    });
}

fn broken(
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    source: &str,
    skill: &str,
    msg: String,
) {
    summary.broken += 1;
    actions.push(Action {
        source: Some(source.to_string()),
        skill: Some(skill.to_string()),
        status: "broken".into(),
        error: Some(msg),
    });
}

/// Desired plugin entry names for a source, without network: the config list,
/// or the locked plugins for a wildcard.
fn desired_plugin_names(src: &PluginSourceSpec, lock: &LockFile) -> Vec<String> {
    match &src.plugins {
        PluginsField::List(names) => names.clone(),
        PluginsField::Wildcard(s) if s == "*" => lock
            .assets
            .values()
            .filter(|a| a.kind == PLUGIN && a.source == src.source)
            .map(|a| plugin_of(&a.name).to_string())
            .collect(),
        PluginsField::Wildcard(_) => Vec::new(),
    }
}

/// Fetch when a wildcard was never resolved, a plugin has no lock entry, or the
/// configured ref moved. Settings drift alone never needs the network.
fn needs_fetch(src: &PluginSourceSpec, desired: &[String], lock: &LockFile) -> bool {
    if matches!(&src.plugins, PluginsField::Wildcard(s) if s == "*")
        && !lock
            .assets
            .values()
            .any(|a| a.kind == PLUGIN && a.source == src.source)
    {
        return true;
    }
    let expected = src.as_source_spec().expected_revision();
    desired.iter().any(|name| {
        match lock
            .assets
            .get(&plugin_asset_id(&src.source, name))
            .filter(|a| a.kind == PLUGIN)
        {
            None => true,
            // An empty hash means `kst lock` left content it could not vouch for: a
            // moved ref it did not refetch, or new content for a Codex install
            Some(a) => {
                a.hash.is_empty()
                    || (!a.source_revision.is_empty() && a.source_revision != expected)
            }
        }
    })
}

fn locked_satisfiable(
    src: &PluginSourceSpec,
    desired: &[String],
    lock: &LockFile,
) -> std::result::Result<(), String> {
    let present = |name: &str| {
        lock.assets
            .get(&plugin_asset_id(&src.source, name))
            .is_some_and(|a| a.kind == PLUGIN)
    };
    match &src.plugins {
        PluginsField::List(_) => match desired.iter().find(|n| !present(n)) {
            Some(n) => Err(format!(
                "--locked: plugin `{n}` from `{}` is not in the lock",
                src.source
            )),
            None => Ok(()),
        },
        PluginsField::Wildcard(_) if desired.is_empty() => Err(format!(
            "--locked: source `{}` has no plugin entries in the lock",
            src.source
        )),
        PluginsField::Wildcard(_) => Ok(()),
    }
}

/// Remove the `enabledPlugins` keys, marketplace entries and Codex installs
/// Kasetto recorded but the config no longer wants. A marketplace whose source
/// the user changed since is left in place.
fn remove_stale(
    ctx: &SyncContext<'_>,
    lock: &mut LockFile,
    summary: &mut Summary,
    actions: &mut Vec<Action>,
    desired_ids: &HashSet<String>,
    codex: &mut CodexLeg<'_>,
) {
    let mut stale: Vec<(String, AssetEntry)> = lock
        .assets
        .iter()
        .filter(|(id, a)| {
            [PLUGIN, MARKETPLACE, CODEX_MARKETPLACE].contains(&a.kind.as_str())
                && !desired_ids.contains(*id)
        })
        .map(|(id, a)| (id.clone(), a.clone()))
        .collect();
    // Plugins first, so a marketplace is removed after the plugins that used it
    stale.sort_by_key(|(id, a)| (a.kind != PLUGIN, id.clone()));

    for (id, a) in stale {
        let skill = if a.kind == PLUGIN {
            format!("plugin:{}", a.name)
        } else {
            format!("marketplace:{}", a.name)
        };
        if ctx.dry_run {
            summary.removed += 1;
            actions.push(Action {
                source: None,
                skill: Some(skill),
                status: "would_remove".into(),
                error: None,
            });
            continue;
        }
        // The lock entry is the only record that Kasetto wrote these keys, so it
        // outlives a settings file that could not be edited, for the next run to
        // retry. A Codex destination waits the same way while `codex` is missing
        let mut waiting: Vec<&str> = Vec::new();
        let mut failure = None;
        for d in a.destination.split(',').filter(|s| !s.is_empty()) {
            let path = resolve_dest(d, &ctx.scope_root);
            match remove_locked(&a.kind, &path, &a.name, &a.hash, codex.runner) {
                Ok(()) => {}
                Err(RunError::Missing) => {
                    codex.mark_missing();
                    waiting.push(d);
                }
                Err(RunError::Failed(e)) => {
                    failure = Some(format!(
                        "cannot edit {}: {e}",
                        relativize_dest(&path, &ctx.scope_root)
                    ));
                    break;
                }
            }
        }
        match failure {
            Some(msg) => broken(summary, actions, &a.source, &skill, msg),
            None if !waiting.is_empty() => {
                let destination = waiting.join(",");
                lock.save_tracked_asset(&id, AssetEntry { destination, ..a });
            }
            None => {
                lock.remove_tracked_asset(&id);
                summary.removed += 1;
                actions.push(Action {
                    source: None,
                    skill: Some(skill),
                    status: "removed".into(),
                    error: None,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::{Agent, AgentField, Config, Scope};
    use serde_json::Value;
    use std::path::Path;

    const MARKET: &str = r#"{
  "name": "cursor-plugins",
  "owner": { "name": "Cursor" },
  "plugins": [
    { "name": "pstack", "source": "./harness/pstack/claude-code" },
    { "name": "origin-apps", "source": "./origin-apps" }
  ]
}"#;

    fn write(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn market(dir: &str) -> PathBuf {
        let src = temp_dir(dir);
        write(&src.join(".claude-plugin/marketplace.json"), MARKET);
        write(
            &src.join("harness/pstack/claude-code/skills/a/SKILL.md"),
            "a",
        );
        write(&src.join("origin-apps/skills/b/SKILL.md"), "b");
        src
    }

    fn spec(src: &Path, plugins: PluginsField) -> PluginSourceSpec {
        PluginSourceSpec {
            source: src.to_string_lossy().to_string(),
            branch: None,
            git_ref: None,
            sub_dir: None,
            plugins,
        }
    }

    fn names(n: &[&str]) -> PluginsField {
        PluginsField::List(n.iter().map(|s| s.to_string()).collect())
    }

    fn cfg_with(tools: Vec<Agent>, plugins: Vec<PluginSourceSpec>) -> Config {
        Config {
            destination: None,
            scope: Some(Scope::Project),
            agent: Some(AgentField::Many(tools)),
            skills: Vec::new(),
            mcps: Vec::new(),
            commands: Vec::new(),
            instructions: Vec::new(),
            subagents: Vec::new(),
            plugins,
            secrets: None,
            audit: None,
        }
    }

    fn ctx<'a>(cfg: &'a Config, project: &'a Path, dry_run: bool, locked: bool) -> SyncContext<'a> {
        SyncContext {
            cfg,
            cfg_dir: project,
            destinations: &[],
            scope_root: project.to_path_buf(),
            scope: Scope::Project,
            dry_run,
            animate: false,
            plain: true,
            update: false,
            update_only: Vec::new(),
            update_local: false,
            locked,
            secrets: crate::secrets::SecretContext::empty(),
        }
    }

    fn run(cfg: &Config, project: &Path, lock: &mut LockFile) -> (Summary, Vec<Action>) {
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_plugins(
            &ctx(cfg, project, false, false),
            lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        (summary, actions)
    }

    /// Run with `--dry-run` and/or a forced refetch of local sources.
    fn run_with(
        cfg: &Config,
        project: &Path,
        lock: &mut LockFile,
        dry_run: bool,
        refetch: bool,
    ) -> (Summary, Vec<Action>) {
        let mut c = ctx(cfg, project, dry_run, false);
        c.update_local = refetch;
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_plugins(&c, lock, &mut summary, &mut actions).unwrap();
        (summary, actions)
    }

    fn settings(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn enables_in_claude_and_copilot_then_stays_unchanged() {
        let src = market("kasetto-plugin-src");
        let project = temp_dir("kasetto-plugin-proj");
        write(
            &project.join(".claude/settings.json"),
            r#"{"model": "sonnet"}"#,
        );
        let cfg = cfg_with(
            vec![Agent::ClaudeCode, Agent::GithubCopilot, Agent::Cursor],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();

        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!(s.installed, 1);
        for rel in [".claude/settings.json", ".github/copilot/settings.json"] {
            let v = settings(&project.join(rel));
            assert_eq!(v["enabledPlugins"]["pstack@cursor-plugins"], true, "{rel}");
            assert_eq!(
                v["extraKnownMarketplaces"]["cursor-plugins"]["source"]["source"],
                "directory"
            );
        }
        assert_eq!(
            settings(&project.join(".claude/settings.json"))["model"],
            "sonnet"
        );
        let entry = &lock.assets[&plugin_asset_id(&src.to_string_lossy(), "pstack")];
        assert_eq!(entry.name, "pstack@cursor-plugins");
        assert_eq!(
            entry.destination,
            ".claude/settings.json,.github/copilot/settings.json"
        );
        assert!(
            lock.assets
                .contains_key(&marketplace_asset_id(&src.to_string_lossy()))
        );

        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!((s.unchanged, s.installed, s.updated), (1, 0, 0));

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn unknown_plugin_is_broken_and_names_the_marketplace() {
        let src = market("kasetto-plugin-missing");
        let project = temp_dir("kasetto-plugin-missing-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(vec![Agent::ClaudeCode], vec![spec(&src, names(&["nope"]))]);
        let mut lock = LockFile::default();
        let (s, actions) = run(&cfg, &project, &mut lock);
        assert_eq!(s.broken, 1);
        let err = actions[0].error.as_deref().unwrap();
        assert!(err.contains("not in marketplace `cursor-plugins`"), "{err}");
        assert!(err.contains("pstack, origin-apps"), "{err}");
        assert!(!project.join(".claude/settings.json").exists());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_hand_declared_marketplace_with_another_source_is_left_alone() {
        let src = market("kasetto-plugin-foreign");
        let project = temp_dir("kasetto-plugin-foreign-proj");
        let original = r#"{"extraKnownMarketplaces": {"cursor-plugins": {"source": {"source": "github", "repo": "fork/plugins"}}}}"#;
        write(&project.join(".claude/settings.json"), original);
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        let (s, actions) = run(&cfg, &project, &mut lock);
        assert_eq!(s.broken, 1);
        assert!(
            actions[0]
                .error
                .as_deref()
                .unwrap()
                .contains("different source")
        );
        assert_eq!(
            fs::read_to_string(project.join(".claude/settings.json")).unwrap(),
            original
        );
        assert!(lock.assets.is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_hand_declared_marketplace_with_the_same_source_is_used_not_owned() {
        let src = market("kasetto-plugin-adopt");
        let project = temp_dir("kasetto-plugin-adopt-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let source = marketplace_source(&cfg.plugins[0], &project).unwrap();
        let path = project.join(".claude/settings.json");
        write_plugins(&path, "cursor-plugins", &source, true, &[]).unwrap();

        let mut lock = LockFile::default();
        assert_eq!(run(&cfg, &project, &mut lock).0.installed, 1);
        assert!(
            !lock
                .assets
                .contains_key(&marketplace_asset_id(&src.to_string_lossy()))
        );

        // Dropping the plugin removes Kasetto's enable key but not the user's marketplace
        let empty = cfg_with(vec![Agent::ClaudeCode], Vec::new());
        assert_eq!(run(&empty, &project, &mut lock).0.removed, 1);
        let v = settings(&path);
        assert!(v.get("enabledPlugins").is_none());
        assert!(v["extraKnownMarketplaces"].get("cursor-plugins").is_some());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn pruning_removes_only_kasetto_keys_and_repairs_drift_offline() {
        let src = market("kasetto-plugin-prune");
        let project = temp_dir("kasetto-plugin-prune-proj");
        let path = project.join(".claude/settings.json");
        write(
            &path,
            r#"{"model": "sonnet", "enabledPlugins": {"mine@x": true}}"#,
        );
        let both = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack", "origin-apps"]))],
        );
        let mut lock = LockFile::default();
        assert_eq!(run(&both, &project, &mut lock).0.installed, 2);

        // A hand edit that drops a key is restored from the lock alone
        let mut v = settings(&path);
        v["enabledPlugins"]
            .as_object_mut()
            .unwrap()
            .remove("pstack@cursor-plugins");
        fs::write(&path, v.to_string()).unwrap();
        fs::remove_dir_all(&src).unwrap();
        let (s, _) = run(&both, &project, &mut lock);
        assert_eq!((s.updated, s.unchanged), (1, 1));
        assert_eq!(
            settings(&path)["enabledPlugins"]["pstack@cursor-plugins"],
            true
        );

        // Removing the whole block prunes both plugins and the marketplace
        let none = cfg_with(vec![Agent::ClaudeCode], Vec::new());
        assert_eq!(run(&none, &project, &mut lock).0.removed, 3);
        assert_eq!(
            settings(&path),
            serde_json::json!({"model": "sonnet", "enabledPlugins": {"mine@x": true}})
        );
        assert!(lock.assets.is_empty());
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn wildcard_enables_every_marketplace_plugin() {
        let src = market("kasetto-plugin-wild");
        let project = temp_dir("kasetto-plugin-wild-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, PluginsField::Wildcard("*".into()))],
        );
        let mut lock = LockFile::default();
        assert_eq!(run(&cfg, &project, &mut lock).0.installed, 2);
        let v = settings(&project.join(".claude/settings.json"));
        assert_eq!(v["enabledPlugins"]["origin-apps@cursor-plugins"], true);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn dry_run_and_locked_write_nothing() {
        let src = market("kasetto-plugin-dry");
        let project = temp_dir("kasetto-plugin-dry-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_plugins(
            &ctx(&cfg, &project, true, false),
            &mut lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        assert_eq!(actions[0].status, "would_install");
        assert!(!project.join(".claude/settings.json").exists());

        let mut summary = Summary::default();
        let mut actions = Vec::new();
        sync_plugins(
            &ctx(&cfg, &project, false, true),
            &mut lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        assert_eq!(summary.failed, 1);
        assert_eq!(actions[0].status, "locked_error");
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn tools_without_a_plugin_target_get_nothing() {
        let src = market("kasetto-plugin-none");
        let project = temp_dir("kasetto-plugin-none-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(vec![Agent::Cursor], vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        let (s, actions) = run(&cfg, &project, &mut lock);
        assert_eq!(s.installed, 0);
        assert!(actions.is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn an_upstream_marketplace_rename_retires_the_old_keys() {
        let src = market("kasetto-plugin-rename");
        let project = temp_dir("kasetto-plugin-rename-proj");
        let path = project.join(".claude/settings.json");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        run(&cfg, &project, &mut lock);

        write(
            &src.join(".claude-plugin/marketplace.json"),
            &MARKET.replace("cursor-plugins", "renamed"),
        );
        let (s, _) = run_with(&cfg, &project, &mut lock, false, true);
        assert_eq!(s.updated, 1);
        let v = settings(&path);
        assert_eq!(
            v["enabledPlugins"],
            serde_json::json!({"pstack@renamed": true})
        );
        assert!(v["extraKnownMarketplaces"].get("cursor-plugins").is_none());

        let none = cfg_with(vec![Agent::ClaudeCode], Vec::new());
        run(&none, &project, &mut lock);
        assert_eq!(settings(&path), serde_json::json!({}));
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn an_unreadable_marketplace_keeps_the_plugins_it_already_enabled() {
        let src = market("kasetto-plugin-unreadable");
        let project = temp_dir("kasetto-plugin-unreadable-proj");
        let path = project.join(".claude/settings.json");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        run(&cfg, &project, &mut lock);

        write(&src.join(".claude-plugin/marketplace.json"), "{ not json");
        let (s, _) = run_with(&cfg, &project, &mut lock, false, true);
        assert_eq!((s.broken, s.removed), (1, 0));
        assert_eq!(
            settings(&path)["enabledPlugins"]["pstack@cursor-plugins"],
            true
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_malformed_settings_file_is_broken_not_fatal() {
        let src = market("kasetto-plugin-badjson");
        let project = temp_dir("kasetto-plugin-badjson-proj");
        let path = project.join(".claude/settings.json");
        write(&path, r#"{"model": "sonnet",}"#);
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        let (s, actions) = run(&cfg, &project, &mut lock);
        assert_eq!((s.broken, s.installed), (1, 0));
        assert!(actions[0].error.as_deref().unwrap().contains("cannot read"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            r#"{"model": "sonnet",}"#
        );
        assert!(lock.assets.is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_dry_run_source_move_is_not_reported_as_hand_declared() {
        let src = market("kasetto-plugin-move-a");
        let fork = market("kasetto-plugin-move-b");
        let project = temp_dir("kasetto-plugin-move-proj");
        fs::create_dir_all(&project).unwrap();
        let mut lock = LockFile::default();
        let first = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        run(&first, &project, &mut lock);

        let moved = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&fork, names(&["pstack"]))],
        );
        let (s, _) = run_with(&moved, &project, &mut lock, true, false);
        assert_eq!(s.broken, 0);
        let (s, _) = run(&moved, &project, &mut lock);
        assert_eq!((s.broken, s.installed), (0, 1));
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&fork);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn two_configured_sources_never_take_over_one_marketplace_name() {
        let a = market("kasetto-plugin-twin-a");
        let b = market("kasetto-plugin-twin-b");
        let project = temp_dir("kasetto-plugin-twin-proj");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&a, names(&["pstack"])), spec(&b, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!((s.installed, s.broken), (1, 1));
        let declared = &settings(&project.join(".claude/settings.json"))["extraKnownMarketplaces"]
            ["cursor-plugins"]["source"]["path"];
        assert!(declared.as_str().unwrap().contains("kasetto-plugin-twin-a"));
        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!((s.unchanged, s.broken), (1, 1));
        let _ = fs::remove_dir_all(&a);
        let _ = fs::remove_dir_all(&b);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_plugin_key_the_user_set_is_never_flipped_or_deleted() {
        let src = market("kasetto-plugin-handkey");
        let project = temp_dir("kasetto-plugin-handkey-proj");
        let path = project.join(".claude/settings.json");
        write(
            &path,
            r#"{"enabledPlugins": {"pstack@cursor-plugins": false, "origin-apps@cursor-plugins": true}}"#,
        );
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack", "origin-apps"]))],
        );
        let mut lock = LockFile::default();
        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!((s.broken, s.installed), (1, 1));
        assert_eq!(
            settings(&path)["enabledPlugins"]["pstack@cursor-plugins"],
            false
        );

        let none = cfg_with(vec![Agent::ClaudeCode], Vec::new());
        run(&none, &project, &mut lock);
        assert_eq!(
            settings(&path)["enabledPlugins"],
            serde_json::json!({"pstack@cursor-plugins": false, "origin-apps@cursor-plugins": true})
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_prune_that_cannot_edit_settings_keeps_the_lock_entry() {
        let src = market("kasetto-plugin-prunefail");
        let project = temp_dir("kasetto-plugin-prunefail-proj");
        let path = project.join(".claude/settings.json");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        run(&cfg, &project, &mut lock);
        fs::write(&path, "{ broken").unwrap();

        let none = cfg_with(vec![Agent::ClaudeCode], Vec::new());
        let (s, _) = run(&none, &project, &mut lock);
        assert_eq!((s.removed, s.broken), (0, 2));
        assert!(
            lock.assets
                .contains_key(&plugin_asset_id(&src.to_string_lossy(), "pstack"))
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn an_empty_lock_hash_forces_a_fetch() {
        let s = spec(Path::new("/m"), names(&["pstack"]));
        let mut lock = LockFile::default();
        let mut entry = AssetEntry {
            kind: PLUGIN.into(),
            name: "pstack@m".into(),
            hash: "h".into(),
            source: s.source.clone(),
            destination: String::new(),
            source_revision: String::new(),
            has_secrets: false,
        };
        lock.save_tracked_asset(&plugin_asset_id(&s.source, "pstack"), entry.clone());
        assert!(!needs_fetch(&s, &["pstack".into()], &lock));
        entry.hash.clear();
        lock.save_tracked_asset(&plugin_asset_id(&s.source, "pstack"), entry);
        assert!(needs_fetch(&s, &["pstack".into()], &lock));
    }

    #[test]
    fn offline_repair_keeps_the_marketplace_revision() {
        let src = market("kasetto-plugin-rev");
        let project = temp_dir("kasetto-plugin-rev-proj");
        let path = project.join(".claude/settings.json");
        fs::create_dir_all(&project).unwrap();
        let cfg = cfg_with(
            vec![Agent::ClaudeCode],
            vec![spec(&src, names(&["pstack"]))],
        );
        let mut lock = LockFile::default();
        run(&cfg, &project, &mut lock);
        let mp_id = marketplace_asset_id(&src.to_string_lossy());
        lock.assets.get_mut(&mp_id).unwrap().source_revision = "abc123".into();

        fs::write(&path, "{}").unwrap();
        let (s, _) = run(&cfg, &project, &mut lock);
        assert_eq!(s.updated, 1);
        assert_eq!(lock.assets[&mp_id].source_revision, "abc123");
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    // == Codex ==

    /// Stands in for Codex 0.173 on a temp `$CODEX_HOME`: records each argv and
    /// edits `config.toml` and the plugin cache the way the real commands do.
    struct FakeCodex {
        home: PathBuf,
        available: bool,
        /// The manifest name `marketplace add` reports for a git source.
        git_name: String,
        /// A name Codex reads from `.agents/plugins/marketplace.json` instead.
        agents_name: Option<String>,
        /// The manifest `marketplace add` clones for a git source.
        git_manifest: String,
        /// Commands containing this text fail, after being recorded.
        fail: std::cell::RefCell<Option<&'static str>>,
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl FakeCodex {
        fn new(project: &Path) -> Self {
            FakeCodex {
                home: project.join("codex"),
                available: true,
                git_name: "cursor-plugins".into(),
                agents_name: None,
                git_manifest: MARKET.into(),
                fail: Default::default(),
                calls: Default::default(),
            }
        }

        fn config(&self) -> PathBuf {
            self.home.join("config.toml")
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn doc(&self) -> toml::Table {
            read_doc(&self.config())
        }

        fn table<'d>(doc: &'d mut toml::Table, key: &str) -> &'d mut toml::Table {
            doc.entry(key)
                .or_insert_with(|| toml::Table::new().into())
                .as_table_mut()
                .unwrap()
        }
    }

    fn read_doc(config: &Path) -> toml::Table {
        fs::read_to_string(config)
            .map(|t| toml::from_str(&t).unwrap())
            .unwrap_or_default()
    }

    impl CodexRunner for FakeCodex {
        fn available(&self) -> bool {
            self.available
        }

        fn run(&self, config: &Path, args: &[&str]) -> std::result::Result<String, RunError> {
            if !self.available {
                return Err(RunError::Missing);
            }
            let line = args.join(" ");
            self.calls.borrow_mut().push(line.clone());
            if let Some(f) = *self.fail.borrow()
                && line.contains(f)
            {
                return Err(RunError::Failed(format!("`codex {line}` failed: boom")));
            }
            // Acts on the home it is pointed at, as `CODEX_HOME` makes real Codex do
            let home = config.parent().unwrap();
            let mut doc = read_doc(config);
            match args {
                ["plugin", "marketplace", "add", source, rest @ ..] => {
                    let git_ref = rest
                        .windows(2)
                        .find(|w| w[0] == "--ref")
                        .map(|w| w[1].to_string());
                    let (name, source_type, recorded) = if Path::new(source).is_absolute() {
                        let manifest = CODEX_MANIFESTS
                            .iter()
                            .map(|m| Path::new(source).join(m))
                            .find(|p| p.is_file())
                            .unwrap();
                        let m: Value =
                            serde_json::from_str(&fs::read_to_string(manifest).unwrap()).unwrap();
                        (
                            m["name"].as_str().unwrap().to_string(),
                            "local",
                            source.to_string(),
                        )
                    } else {
                        (self.git_name.clone(), "git", format!("{source}.git"))
                    };
                    let name = self.agents_name.clone().unwrap_or(name);
                    let mut entry = toml::Table::new();
                    entry.insert("source_type".into(), source_type.into());
                    entry.insert("source".into(), recorded.into());
                    if let Some(r) = git_ref {
                        entry.insert("ref".into(), r.into());
                    }
                    let markets = Self::table(&mut doc, "marketplaces");
                    let already = match markets.get(&name).and_then(toml::Value::as_table) {
                        None => false,
                        Some(old) => {
                            let same = ["source_type", "source", "ref"]
                                .iter()
                                .all(|k| old.get(*k) == entry.get(*k));
                            if !same {
                                return Err(RunError::Failed(format!(
                                    "marketplace '{name}' is already added from a different source; remove it before adding this source"
                                )));
                            }
                            true
                        }
                    };
                    let git = source_type == "git";
                    markets.insert(name.clone(), entry.into());
                    write(config, &toml::to_string(&doc).unwrap());
                    if git && !already {
                        write(
                            &home
                                .join(".tmp/marketplaces")
                                .join(&name)
                                .join(".claude-plugin/marketplace.json"),
                            &self.git_manifest,
                        );
                    }
                    Ok(serde_json::json!({
                        "marketplaceName": name,
                        "installedRoot": "/x",
                        "alreadyAdded": already
                    })
                    .to_string())
                }
                ["plugin", "marketplace", "remove", name] => {
                    let markets = Self::table(&mut doc, "marketplaces");
                    if markets.remove(*name).is_none() {
                        return Err(RunError::Failed(format!(
                            "marketplace `{name}` is not configured or installed"
                        )));
                    }
                    if markets.is_empty() {
                        doc.remove("marketplaces");
                    }
                    write(config, &toml::to_string(&doc).unwrap());
                    let _ = fs::remove_dir_all(home.join(".tmp/marketplaces").join(name));
                    Ok(String::new())
                }
                ["plugin", "marketplace", "upgrade", _] => Ok(String::new()),
                ["plugin", "add", id, "--json"] => {
                    let (plugin, market) = id.rsplit_once('@').unwrap();
                    if Self::table(&mut doc, "marketplaces").get(market).is_none() {
                        return Err(RunError::Failed(format!(
                            "plugin `{plugin}` was not found in marketplace `{market}`"
                        )));
                    }
                    let mut entry = toml::Table::new();
                    entry.insert("enabled".into(), true.into());
                    Self::table(&mut doc, "plugins").insert(id.to_string(), entry.into());
                    write(config, &toml::to_string(&doc).unwrap());
                    fs::create_dir_all(
                        home.join("plugins/cache")
                            .join(market)
                            .join(plugin)
                            .join("local"),
                    )
                    .unwrap();
                    Ok(serde_json::json!({ "pluginId": id }).to_string())
                }
                ["plugin", "remove", id] => {
                    let (plugin, market) = id.rsplit_once('@').unwrap();
                    let plugins = Self::table(&mut doc, "plugins");
                    plugins.remove(*id);
                    if plugins.is_empty() {
                        doc.remove("plugins");
                    }
                    write(config, &toml::to_string(&doc).unwrap());
                    let _ =
                        fs::remove_dir_all(home.join("plugins/cache").join(market).join(plugin));
                    Ok(String::new())
                }
                _ => panic!("unexpected codex call: {args:?}"),
            }
        }
    }

    fn codex_only(codex: &FakeCodex) -> Vec<PluginTarget> {
        vec![PluginTarget::Codex {
            config: codex.config(),
        }]
    }

    fn claude_and_codex(project: &Path, codex: &FakeCodex) -> Vec<PluginTarget> {
        vec![
            PluginTarget::Settings {
                path: project.join(".claude/settings.json"),
            },
            PluginTarget::Codex {
                config: codex.config(),
            },
        ]
    }

    struct CodexRun {
        summary: Summary,
        actions: Vec<Action>,
        warnings: Vec<String>,
    }

    fn run_codex(
        cfg: &Config,
        project: &Path,
        lock: &mut LockFile,
        targets: &[PluginTarget],
        codex: &FakeCodex,
        dry_run: bool,
        locked: bool,
    ) -> CodexRun {
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        let warnings = sync_with(
            &ctx(cfg, project, dry_run, locked),
            targets,
            codex,
            lock,
            &mut summary,
            &mut actions,
        )
        .unwrap();
        CodexRun {
            summary,
            actions,
            warnings,
        }
    }

    fn codex_cfg(plugins: Vec<PluginSourceSpec>) -> Config {
        cfg_with(vec![Agent::Codex], plugins)
    }

    fn add_cmd(src: &Path) -> String {
        format!("plugin marketplace add {} --json", src.display())
    }

    const INSTALL_PSTACK: &str = "plugin add pstack@cursor-plugins --json";

    /// The manifests Codex reads, in its order.
    const CODEX_MANIFESTS: [&str; 4] = [
        ".agents/plugins/marketplace.json",
        ".agents/plugins/api_marketplace.json",
        ".claude-plugin/marketplace.json",
        ".cursor-plugin/marketplace.json",
    ];

    fn github_entry_market() -> String {
        MARKET.replace(
            r#"{ "name": "origin-apps", "source": "./origin-apps" }"#,
            r#"{ "name": "origin-apps", "source": "./origin-apps" },
    { "name": "remote", "source": { "source": "github", "repo": "o/r" } }"#,
        )
    }

    fn market_with_github_entry(dir: &str) -> PathBuf {
        let src = market(dir);
        write(
            &src.join(".claude-plugin/marketplace.json"),
            &github_entry_market(),
        );
        src
    }

    /// Move the manifest to where only Codex looks, so a Kasetto fetch of this
    /// source would fail with a broken row while Codex still reads it.
    fn hide_manifest_from_kasetto(src: &Path) {
        let agents = src.join(".agents/plugins/marketplace.json");
        fs::create_dir_all(agents.parent().unwrap()).unwrap();
        fs::rename(src.join(".claude-plugin/marketplace.json"), agents).unwrap();
    }

    /// A lock that already holds `pstack` from a source, so a sync needs no fetch.
    fn locked_pstack(source: &str, revision: &str, destination: &str) -> LockFile {
        let mut lock = LockFile::default();
        lock.save_tracked_asset(
            &plugin_asset_id(source, "pstack"),
            AssetEntry {
                kind: PLUGIN.into(),
                name: "pstack@cursor-plugins".into(),
                hash: "h".into(),
                source: source.into(),
                destination: destination.into(),
                source_revision: revision.into(),
                has_secrets: false,
            },
        );
        lock
    }

    #[test]
    fn codex_installs_then_a_second_sync_spawns_nothing() {
        let src = market("kasetto-codex-fresh");
        let project = temp_dir("kasetto-codex-fresh-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.installed, o.summary.broken), (1, 0));
        assert_eq!(codex.calls(), [add_cmd(&src), INSTALL_PSTACK.to_string()]);
        assert_eq!(
            plugin_state(&codex.config(), "pstack@cursor-plugins").unwrap(),
            PluginState::Enabled
        );
        let source = src.to_string_lossy();
        assert_eq!(
            lock.assets[&plugin_asset_id(&source, "pstack")].destination,
            "codex/config.toml"
        );
        let mp = &lock.assets[&codex_marketplace_asset_id(&source)];
        assert_eq!(
            (mp.kind.as_str(), mp.name.as_str()),
            (CODEX_MARKETPLACE, "cursor-plugins")
        );
        assert_eq!(mp.destination, "codex/config.toml");

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(
            (o.summary.unchanged, o.summary.installed, o.summary.updated),
            (1, 0, 0)
        );
        assert_eq!(codex.calls().len(), 2);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_and_settings_share_one_lock_entry_that_a_skipped_codex_run_keeps() {
        let src = market("kasetto-codex-shared");
        let project = temp_dir("kasetto-codex-shared-proj");
        let mut codex = FakeCodex::new(&project);
        let targets = claude_and_codex(&project, &codex);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        let id = plugin_asset_id(&src.to_string_lossy(), "pstack");
        assert_eq!(
            lock.assets[&id].destination,
            ".claude/settings.json,codex/config.toml"
        );

        // Codex now needs a reinstall it cannot get, while the settings key is repaired
        fs::remove_dir_all(codex.home.join("plugins/cache")).unwrap();
        fs::write(project.join(".claude/settings.json"), "{}").unwrap();
        codex.available = false;
        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!((o.summary.updated, o.summary.broken), (1, 0));
        assert_eq!(o.warnings, [CODEX_MISSING]);
        assert_eq!(
            lock.assets[&id].destination,
            ".claude/settings.json,codex/config.toml"
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_hand_installed_plugin_is_used_not_claimed_or_pruned() {
        let src = market("kasetto-codex-hand");
        let project = temp_dir("kasetto-codex-hand-proj");
        let codex = FakeCodex::new(&project);
        write(
            &codex.config(),
            "[plugins.\"pstack@cursor-plugins\"]\nenabled = true\n",
        );
        let targets = claude_and_codex(&project, &codex);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!(o.summary.installed, 1);
        assert!(codex.calls().is_empty());
        assert_eq!(
            lock.assets[&plugin_asset_id(&src.to_string_lossy(), "pstack")].destination,
            ".claude/settings.json"
        );

        let none = codex_cfg(Vec::new());
        let o = run_codex(&none, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!(o.summary.removed, 2);
        assert!(codex.calls().is_empty());
        assert_eq!(
            plugin_state(&codex.config(), "pstack@cursor-plugins").unwrap(),
            PluginState::Enabled
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_plugin_turned_off_by_hand_is_broken_and_stays_off() {
        let src = market("kasetto-codex-off");
        let project = temp_dir("kasetto-codex-off-proj");
        let codex = FakeCodex::new(&project);
        write(
            &codex.config(),
            "[plugins.\"pstack@cursor-plugins\"]\nenabled = false\n",
        );
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.broken, o.summary.installed), (1, 0));
        assert!(
            o.actions[0]
                .error
                .as_deref()
                .unwrap()
                .contains("turned off by hand")
        );
        assert!(codex.calls().is_empty());
        assert_eq!(
            plugin_state(&codex.config(), "pstack@cursor-plugins").unwrap(),
            PluginState::Disabled
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_ref_change_removes_and_re_adds_the_marketplace() {
        let project = temp_dir("kasetto-codex-ref-proj");
        let codex = FakeCodex::new(&project);
        let source = "https://github.com/cursor/plugins";
        // What an earlier sync at `v1` left behind
        codex
            .run(
                &codex.config(),
                &[
                    "plugin",
                    "marketplace",
                    "add",
                    source,
                    "--ref",
                    "v1",
                    "--json",
                ],
            )
            .unwrap();
        codex
            .run(
                &codex.config(),
                &["plugin", "add", "pstack@cursor-plugins", "--json"],
            )
            .unwrap();
        codex.calls.borrow_mut().clear();
        let mut lock = locked_pstack(source, "ref:v2", "codex/config.toml");
        let v1 = codex::marketplace_table(&codex.config(), "cursor-plugins")
            .unwrap()
            .unwrap();
        lock.save_tracked_asset(
            &codex_marketplace_asset_id(source),
            AssetEntry {
                kind: CODEX_MARKETPLACE.into(),
                name: "cursor-plugins".into(),
                hash: v1.hash(),
                source: source.into(),
                destination: "codex/config.toml".into(),
                source_revision: String::new(),
                has_secrets: false,
            },
        );
        let mut s = spec(Path::new(source), names(&["pstack"]));
        s.git_ref = Some("v2".into());
        let cfg = codex_cfg(vec![s]);

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.updated, o.summary.broken), (1, 0));
        assert_eq!(
            codex.calls(),
            [
                "plugin marketplace remove cursor-plugins",
                "plugin marketplace add https://github.com/cursor/plugins --ref v2 --json",
                INSTALL_PSTACK,
            ]
        );
        let v2 = codex::marketplace_table(&codex.config(), "cursor-plugins")
            .unwrap()
            .unwrap();
        assert_eq!(v2.git_ref.as_deref(), Some("v2"));
        assert_eq!(
            lock.assets[&codex_marketplace_asset_id(source)].hash,
            v2.hash()
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_prune_removes_the_plugin_then_the_marketplace_kasetto_added() {
        let src = market("kasetto-codex-prune");
        let project = temp_dir("kasetto-codex-prune-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        codex.calls.borrow_mut().clear();

        let none = codex_cfg(Vec::new());
        let o = run_codex(
            &none,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.removed, 2);
        assert_eq!(
            codex.calls(),
            [
                "plugin remove pstack@cursor-plugins",
                "plugin marketplace remove cursor-plugins",
            ]
        );
        assert!(lock.assets.is_empty());
        assert!(codex.doc().is_empty());
        assert!(
            !codex
                .home
                .join("plugins/cache/cursor-plugins/pstack")
                .exists()
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_prune_after_codex_home_moved_cleans_the_recorded_home_only() {
        let src = market("kasetto-codex-homes");
        let project = temp_dir("kasetto-codex-homes-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        // The user's own install of the same plugin in the home `$CODEX_HOME` now names
        let other = project.join("codex-b/config.toml");
        let path = src.to_string_lossy().to_string();
        codex
            .run(&other, &["plugin", "marketplace", "add", &path, "--json"])
            .unwrap();
        codex
            .run(
                &other,
                &["plugin", "add", "pstack@cursor-plugins", "--json"],
            )
            .unwrap();
        let moved = vec![PluginTarget::Codex {
            config: other.clone(),
        }];

        run_codex(
            &codex_cfg(Vec::new()),
            &project,
            &mut lock,
            &moved,
            &codex,
            false,
            false,
        );
        assert!(lock.assets.is_empty());
        assert!(codex.doc().is_empty());
        assert!(
            !project
                .join("codex/plugins/cache/cursor-plugins/pstack")
                .exists()
        );
        let theirs = read_doc(&other);
        assert!(theirs["plugins"].get("pstack@cursor-plugins").is_some());
        assert!(
            codex::marketplace_table(&other, "cursor-plugins")
                .unwrap()
                .is_some()
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_prune_skips_a_recorded_home_that_is_gone() {
        let src = market("kasetto-codex-gone");
        let project = temp_dir("kasetto-codex-gone-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        fs::remove_dir_all(&codex.home).unwrap();
        codex.calls.borrow_mut().clear();
        let moved = vec![PluginTarget::Codex {
            config: project.join("codex-b/config.toml"),
        }];

        let o = run_codex(
            &codex_cfg(Vec::new()),
            &project,
            &mut lock,
            &moved,
            &codex,
            false,
            false,
        );
        assert!(codex.calls().is_empty());
        assert_eq!(o.summary.broken, 0);
        assert!(lock.assets.is_empty());
        assert!(!codex.home.exists());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_hand_added_marketplace_is_used_but_never_removed() {
        let src = market("kasetto-codex-handmp");
        let project = temp_dir("kasetto-codex-handmp-proj");
        let codex = FakeCodex::new(&project);
        let path = src.to_string_lossy().to_string();
        codex
            .run(
                &codex.config(),
                &["plugin", "marketplace", "add", &path, "--json"],
            )
            .unwrap();
        codex.calls.borrow_mut().clear();
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.installed, 1);
        assert_eq!(codex.calls(), [add_cmd(&src), INSTALL_PSTACK.to_string()]);
        assert!(!lock.assets.contains_key(&codex_marketplace_asset_id(&path)));

        codex.calls.borrow_mut().clear();
        let none = codex_cfg(Vec::new());
        run_codex(
            &none,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(codex.calls(), ["plugin remove pstack@cursor-plugins"]);
        assert!(
            codex::marketplace_table(&codex.config(), "cursor-plugins")
                .unwrap()
                .is_some()
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_marketplace_conflict_is_broken_and_installs_nothing() {
        let src = market("kasetto-codex-conflict");
        let project = temp_dir("kasetto-codex-conflict-proj");
        let codex = FakeCodex::new(&project);
        let original = "[marketplaces.cursor-plugins]\nsource_type = \"git\"\nsource = \"https://github.com/fork/plugins.git\"\n";
        write(&codex.config(), original);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.broken, o.summary.installed), (1, 0));
        let err = o.actions[0].error.as_deref().unwrap();
        assert!(
            err.contains("already added from a different source"),
            "{err}"
        );
        assert_eq!(codex.calls(), [add_cmd(&src)]);
        assert_eq!(fs::read_to_string(codex.config()).unwrap(), original);
        assert!(lock.assets.is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_reading_another_marketplace_name_is_broken_and_rolled_back() {
        let src = market("kasetto-codex-rename");
        let project = temp_dir("kasetto-codex-rename-proj");
        let mut codex = FakeCodex::new(&project);
        codex.agents_name = Some("agents-plugins".into());
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.broken, o.summary.installed), (1, 0));
        assert!(
            o.actions[0]
                .error
                .as_deref()
                .unwrap()
                .contains("`agents-plugins`")
        );
        assert_eq!(
            codex.calls(),
            [
                add_cmd(&src),
                "plugin marketplace remove agents-plugins".to_string()
            ]
        );
        assert!(codex.doc().is_empty());
        assert!(lock.assets.is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_missing_is_one_warning_and_not_a_failure() {
        let src = market("kasetto-codex-missing");
        let project = temp_dir("kasetto-codex-missing-proj");
        let mut codex = FakeCodex::new(&project);
        codex.available = false;
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack", "origin-apps"]))]);

        let mut lock = LockFile::default();
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &claude_and_codex(&project, &codex),
            &codex,
            false,
            false,
        );
        assert_eq!(
            (o.summary.installed, o.summary.broken, o.summary.failed),
            (2, 0, 0)
        );
        assert_eq!(o.warnings, [CODEX_MISSING]);
        assert!(
            lock.assets
                .values()
                .filter(|a| a.kind == PLUGIN)
                .all(|a| a.destination == ".claude/settings.json")
        );

        // With Codex the only target there is nothing to report or record
        let mut lock = LockFile::default();
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert!(o.actions.is_empty());
        assert_eq!(o.warnings, [CODEX_MISSING]);
        assert!(lock.assets.is_empty());
        assert!(!codex.config().exists());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_wildcard_skips_a_github_entry_with_a_warning() {
        let src = market_with_github_entry("kasetto-codex-wild");
        let project = temp_dir("kasetto-codex-wild-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, PluginsField::Wildcard("*".into()))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.installed, o.summary.broken), (2, 0));
        assert_eq!(o.warnings.len(), 1);
        assert!(o.warnings[0].contains("remote"), "{}", o.warnings[0]);
        assert!(!codex.calls().iter().any(|c| c.contains("remote@")));
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    fn claude_only(project: &Path) -> Vec<PluginTarget> {
        vec![PluginTarget::Settings {
            path: project.join(".claude/settings.json"),
        }]
    }

    #[test]
    fn codex_added_to_a_synced_wildcard_installs_what_it_can_load_without_a_fetch() {
        let src = market_with_github_entry("kasetto-codex-later");
        let project = temp_dir("kasetto-codex-later-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, PluginsField::Wildcard("*".into()))]);
        let targets = claude_and_codex(&project, &codex);
        let mut lock = LockFile::default();
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &claude_only(&project),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.installed, 3);
        hide_manifest_from_kasetto(&src);

        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!(
            (o.summary.broken, o.summary.updated, o.summary.unchanged),
            (0, 2, 1),
            "{:?}",
            o.actions
        );
        assert!(o.warnings[0].contains("remote"), "{:?}", o.warnings);
        let mut calls = codex.calls();
        calls.sort();
        assert_eq!(
            calls,
            [
                "plugin add origin-apps@cursor-plugins --json".to_string(),
                "plugin add pstack@cursor-plugins --json".to_string(),
                add_cmd(&src),
            ]
        );

        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!((o.summary.broken, o.summary.unchanged), (0, 3));
        assert!(o.warnings[0].contains("remote"), "{:?}", o.warnings);
        assert_eq!(codex.calls().len(), 3);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_wildcard_github_entry_resync_neither_fetches_nor_spawns() {
        let src = market_with_github_entry("kasetto-codex-wild-again");
        let project = temp_dir("kasetto-codex-wild-again-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, PluginsField::Wildcard("*".into()))]);
        let targets = claude_and_codex(&project, &codex);
        let mut lock = LockFile::default();
        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!((o.summary.installed, o.summary.broken), (3, 0));
        let calls = codex.calls();
        hide_manifest_from_kasetto(&src);

        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!(
            (o.summary.unchanged, o.summary.broken),
            (3, 0),
            "{:?}",
            o.actions
        );
        assert_eq!(o.warnings.len(), 1);
        assert!(o.warnings[0].contains("remote"), "{}", o.warnings[0]);
        assert_eq!(codex.calls(), calls);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_named_github_entry_is_broken_each_run_without_a_fetch() {
        let src = market_with_github_entry("kasetto-codex-named-again");
        let project = temp_dir("kasetto-codex-named-again-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack", "remote"]))]);
        let targets = claude_and_codex(&project, &codex);
        let mut lock = LockFile::default();
        let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
        assert_eq!((o.summary.installed, o.summary.broken), (1, 1));
        let calls = codex.calls();
        hide_manifest_from_kasetto(&src);

        for _ in 0..2 {
            let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
            assert_eq!(
                (o.summary.unchanged, o.summary.broken),
                (1, 1),
                "{:?}",
                o.actions
            );
            let err = o.actions.iter().find_map(|a| a.error.as_deref()).unwrap();
            assert!(err.contains("Codex cannot load"), "{err}");
            assert_eq!(codex.calls(), calls);
            assert_eq!(
                settings(&project.join(".claude/settings.json"))["enabledPlugins"]["remote@cursor-plugins"],
                true
            );
        }
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_plugin_turned_off_by_hand_is_broken_each_run_without_a_fetch() {
        let src = market("kasetto-codex-off-again");
        let project = temp_dir("kasetto-codex-off-again-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();
        run_codex(
            &cfg,
            &project,
            &mut lock,
            &claude_only(&project),
            &codex,
            false,
            false,
        );
        write(
            &codex.config(),
            "[plugins.\"pstack@cursor-plugins\"]\nenabled = false\n",
        );
        hide_manifest_from_kasetto(&src);

        let targets = claude_and_codex(&project, &codex);
        for _ in 0..2 {
            let o = run_codex(&cfg, &project, &mut lock, &targets, &codex, false, false);
            assert_eq!(o.summary.broken, 1, "{:?}", o.actions);
            let err = o.actions[0].error.as_deref().unwrap();
            assert!(err.contains("turned off by hand"), "{err}");
            assert!(codex.calls().is_empty());
            assert_eq!(
                plugin_state(&codex.config(), "pstack@cursor-plugins").unwrap(),
                PluginState::Disabled
            );
        }
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_named_github_entry_is_broken() {
        let src = market_with_github_entry("kasetto-codex-named");
        let project = temp_dir("kasetto-codex-named-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["remote"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.broken, 1);
        assert!(
            o.actions[0]
                .error
                .as_deref()
                .unwrap()
                .contains("Codex cannot load")
        );
        assert_eq!(codex.calls(), [add_cmd(&src)]);

        // Never locked, so it is fetched again, but judged from Codex's copy
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.broken, 1);
        assert_eq!(codex.calls(), [add_cmd(&src)]);
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            true,
            false,
        );
        assert_eq!((o.summary.broken, o.summary.installed), (1, 0));
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_named_github_entry_stays_enabled_for_claude() {
        let src = market_with_github_entry("kasetto-codex-named-claude");
        let project = temp_dir("kasetto-codex-named-claude-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["remote"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &claude_and_codex(&project, &codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.installed, o.summary.broken), (0, 1));
        assert_eq!(o.actions.len(), 1);
        assert_eq!(codex.calls(), [add_cmd(&src)]);
        assert_eq!(
            settings(&project.join(".claude/settings.json"))["enabledPlugins"]["remote@cursor-plugins"],
            true
        );
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_git_sub_dir_source_is_skipped_with_a_warning() {
        let project = temp_dir("kasetto-codex-subdir-proj");
        let codex = FakeCodex::new(&project);
        let source = "https://github.com/cursor/plugins";
        let mut lock = locked_pstack(source, "branch:main", "");
        let mut s = spec(Path::new(source), names(&["pstack"]));
        s.sub_dir = Some("market".into());
        let cfg = codex_cfg(vec![s]);

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &claude_and_codex(&project, &codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.updated, o.summary.broken), (1, 0));
        assert!(codex.calls().is_empty());
        assert_eq!(o.warnings.len(), 1);
        assert!(o.warnings[0].contains("sub-dir"), "{}", o.warnings[0]);
        assert_eq!(
            settings(&project.join(".claude/settings.json"))["enabledPlugins"]["pstack@cursor-plugins"],
            true
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_dry_run_spawns_nothing() {
        let src = market("kasetto-codex-dry");
        let project = temp_dir("kasetto-codex-dry-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let mut lock = LockFile::default();

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            true,
            false,
        );
        assert_eq!(o.actions[0].status, "would_install");
        assert!(codex.calls().is_empty());
        assert!(!codex.config().exists());

        run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        codex.calls.borrow_mut().clear();
        let none = codex_cfg(Vec::new());
        let o = run_codex(
            &none,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            true,
            false,
        );
        assert_eq!(o.summary.removed, 2);
        assert!(codex.calls().is_empty());
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_locked_spawns_no_install() {
        let src = market("kasetto-codex-locked");
        let project = temp_dir("kasetto-codex-locked-proj");
        let codex = FakeCodex::new(&project);
        let source = src.to_string_lossy().to_string();
        let mut lock = locked_pstack(&source, "local", "");
        // --locked holds a local source to its locked hash, so pin the real one
        let real = read_marketplace(&src)
            .unwrap()
            .plugins
            .iter()
            .find(|p| p.name == "pstack")
            .unwrap()
            .hash(&src)
            .unwrap();
        lock.assets
            .get_mut(&plugin_asset_id(&source, "pstack"))
            .unwrap()
            .hash = real;
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);

        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            true,
        );
        assert_eq!((o.summary.failed, o.summary.broken), (0, 0));
        assert!(codex.calls().is_empty());
        assert_eq!(o.warnings.len(), 1);
        assert!(o.warnings[0].contains("--locked"), "{}", o.warnings[0]);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_failed_update_keeps_the_old_hash_so_the_next_run_retries() {
        let src = market("kasetto-codex-retry");
        let project = temp_dir("kasetto-codex-retry-proj");
        let codex = FakeCodex::new(&project);
        let cfg = codex_cfg(vec![spec(&src, names(&["pstack"]))]);
        let targets = codex_only(&codex);
        let mut lock = LockFile::default();
        let refetch = |lock: &mut LockFile| {
            let mut c = ctx(&cfg, &project, false, false);
            c.update_local = true;
            let mut summary = Summary::default();
            let mut actions = Vec::new();
            sync_with(&c, &targets, &codex, lock, &mut summary, &mut actions).unwrap();
            summary
        };
        refetch(&mut lock);
        let id = plugin_asset_id(&src.to_string_lossy(), "pstack");
        let installed_hash = lock.assets[&id].hash.clone();

        write(
            &src.join("harness/pstack/claude-code/skills/a/SKILL.md"),
            "a, revised",
        );
        *codex.fail.borrow_mut() = Some("plugin add");
        let s = refetch(&mut lock);
        assert_eq!((s.broken, s.updated), (1, 0));
        assert_eq!(lock.assets[&id].hash, installed_hash);

        *codex.fail.borrow_mut() = None;
        codex.calls.borrow_mut().clear();
        let s = refetch(&mut lock);
        assert_eq!((s.broken, s.updated), (0, 1));
        assert_eq!(codex.calls(), [add_cmd(&src), INSTALL_PSTACK.to_string()]);
        assert_ne!(lock.assets[&id].hash, installed_hash);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_re_adds_a_marketplace_a_failed_repoint_removed() {
        let project = temp_dir("kasetto-codex-repoint-proj");
        let codex = FakeCodex::new(&project);
        let source = "https://github.com/cursor/plugins";
        codex
            .run(
                &codex.config(),
                &[
                    "plugin",
                    "marketplace",
                    "add",
                    source,
                    "--ref",
                    "v1",
                    "--json",
                ],
            )
            .unwrap();
        codex
            .run(
                &codex.config(),
                &["plugin", "add", "pstack@cursor-plugins", "--json"],
            )
            .unwrap();
        codex.calls.borrow_mut().clear();
        let mut lock = locked_pstack(source, "ref:v2", "codex/config.toml");
        let v1 = codex::marketplace_table(&codex.config(), "cursor-plugins")
            .unwrap()
            .unwrap();
        lock.save_tracked_asset(
            &codex_marketplace_asset_id(source),
            AssetEntry {
                kind: CODEX_MARKETPLACE.into(),
                name: "cursor-plugins".into(),
                hash: v1.hash(),
                source: source.into(),
                destination: "codex/config.toml".into(),
                source_revision: String::new(),
                has_secrets: false,
            },
        );
        let mut s = spec(Path::new(source), names(&["pstack"]));
        s.git_ref = Some("v2".into());
        let cfg = codex_cfg(vec![s]);

        *codex.fail.borrow_mut() = Some("marketplace add");
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!(o.summary.broken, 1);
        assert!(
            codex::marketplace_table(&codex.config(), "cursor-plugins")
                .unwrap()
                .is_none()
        );

        *codex.fail.borrow_mut() = None;
        codex.calls.borrow_mut().clear();
        let o = run_codex(
            &cfg,
            &project,
            &mut lock,
            &codex_only(&codex),
            &codex,
            false,
            false,
        );
        assert_eq!((o.summary.updated, o.summary.broken), (1, 0));
        assert_eq!(
            codex.calls(),
            [
                "plugin marketplace add https://github.com/cursor/plugins --ref v2 --json",
                INSTALL_PSTACK,
            ]
        );
        assert!(
            lock.assets
                .contains_key(&codex_marketplace_asset_id(source))
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn kst_lock_repin_keeps_ownership_of_the_declared_marketplace() {
        let project = temp_dir("kasetto-lock-repin-proj");
        let codex = FakeCodex::new(&project);
        let source = "https://github.com/cursor/plugins";
        let targets = vec![PluginTarget::Settings {
            path: project.join(".claude/settings.json"),
        }];
        let cfg_at = |r: &str| {
            let mut s = spec(Path::new(source), names(&["pstack"]));
            s.git_ref = Some(r.into());
            codex_cfg(vec![s])
        };
        // Hand-built fetched plans, so the test needs no network
        let plan_at = |cfg: &Config, r: &str, h: &str| Plan {
            source: source.into(),
            marketplace: "cursor-plugins".into(),
            source_value: marketplace_source(&cfg.plugins[0], &project).unwrap(),
            revision: format!("ref:{r}"),
            plugins: vec![("pstack@cursor-plugins".into(), Some(h.into()))],
            codex: None,
            wildcard: false,
        };
        let apply = |cfg: &Config, plan: &Plan, lock: &mut LockFile| {
            let mut leg = CodexLeg {
                config: None,
                runner: &codex,
                available: None,
                warnings: Vec::new(),
            };
            let mut summary = Summary::default();
            let mut actions = Vec::new();
            apply_plan(
                &ctx(cfg, &project, false, false),
                lock,
                &mut summary,
                &mut actions,
                &targets,
                plan,
                &mut leg,
            )
            .unwrap();
            summary
        };
        let mut lock = LockFile::default();
        let v1 = cfg_at("v1");
        apply(&v1, &plan_at(&v1, "v1", "h1"), &mut lock);

        let v2 = cfg_at("v2");
        crate::commands::lock::refresh_plugin_revisions(&mut lock, &v2);
        let s = apply(&v2, &plan_at(&v2, "v2", "h2"), &mut lock);

        assert_eq!((s.updated, s.broken), (1, 0));
        assert_eq!(
            settings(&project.join(".claude/settings.json"))["extraKnownMarketplaces"]["cursor-plugins"]
                ["source"]["ref"],
            "v2"
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn codex_upgrades_an_owned_git_marketplace_before_installing_new_content() {
        let project = temp_dir("kasetto-codex-upgrade-proj");
        let codex = FakeCodex::new(&project);
        let source = "https://github.com/cursor/plugins";
        codex
            .run(
                &codex.config(),
                &["plugin", "marketplace", "add", source, "--json"],
            )
            .unwrap();
        codex
            .run(
                &codex.config(),
                &["plugin", "add", "pstack@cursor-plugins", "--json"],
            )
            .unwrap();
        codex.calls.borrow_mut().clear();
        let mut lock = locked_pstack(source, "branch:main", "codex/config.toml");
        let table = codex::marketplace_table(&codex.config(), "cursor-plugins")
            .unwrap()
            .unwrap();
        lock.save_tracked_asset(
            &codex_marketplace_asset_id(source),
            AssetEntry {
                kind: CODEX_MARKETPLACE.into(),
                name: "cursor-plugins".into(),
                hash: table.hash(),
                source: source.into(),
                destination: "codex/config.toml".into(),
                source_revision: String::new(),
                has_secrets: false,
            },
        );
        let cfg = codex_cfg(vec![spec(Path::new(source), names(&["pstack"]))]);
        // A fetched plan whose content hash moved on the same branch, built by hand
        // so the test needs no network
        let plan = Plan {
            source: source.into(),
            marketplace: "cursor-plugins".into(),
            source_value: marketplace_source(&cfg.plugins[0], &project).unwrap(),
            revision: "branch:main".into(),
            plugins: vec![("pstack@cursor-plugins".into(), Some("h2".into()))],
            codex: marketplace_args(&cfg.plugins[0], &project).unwrap(),
            wildcard: false,
        };
        let mut leg = CodexLeg {
            config: Some(codex.config()),
            runner: &codex,
            available: None,
            warnings: Vec::new(),
        };
        let mut summary = Summary::default();
        let mut actions = Vec::new();
        apply_plan(
            &ctx(&cfg, &project, false, false),
            &mut lock,
            &mut summary,
            &mut actions,
            &codex_only(&codex),
            &plan,
            &mut leg,
        )
        .unwrap();
        assert_eq!((summary.updated, summary.broken), (1, 0));
        assert_eq!(
            codex.calls(),
            [
                "plugin marketplace add https://github.com/cursor/plugins --json",
                "plugin marketplace upgrade cursor-plugins",
                INSTALL_PSTACK,
            ]
        );
        assert_eq!(lock.assets[&plugin_asset_id(source, "pstack")].hash, "h2");
        let _ = fs::remove_dir_all(&project);
    }
    #[test]
    fn a_grok_session_that_cannot_open_fails_its_row_instead_of_the_sync() {
        let project = temp_dir("kasetto-grok-session-error");
        let cfg = cfg_with(vec![Agent::Grok], Vec::new());
        let targets = [PluginTarget::Grok {
            home: PathBuf::new(),
        }];
        let mut summary = Summary::default();
        let mut actions = Vec::new();

        let result = sync_with(
            &ctx(&cfg, &project, false, false),
            &targets,
            &FakeCodex::new(&project),
            &mut LockFile::default(),
            &mut summary,
            &mut actions,
        );

        assert!(result.is_ok(), "{result:?}");
        assert_eq!((summary.failed, summary.broken), (0, 1));
        assert!(actions.iter().any(|a| a.source.as_deref() == Some("grok")));
        let _ = fs::remove_dir_all(&project);
    }
}
