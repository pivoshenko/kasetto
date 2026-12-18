//! Module that contains `kasetto lock`, which resolves and pins the config into `kasetto.lock` without
//! installing to destinations.
//!
//! Every skill, command, subagent, instruction, and source-based MCP source is
//! materialized, and its section of the lock rebuilt with exactly the entries a
//! sync records, without writing any destination. A skill hashes its source
//! directory, which a verbatim recursive copy reproduces at the destination;
//! the other kinds hash their source file (an MCP pack with its secret
//! placeholders still in it) and take their destinations from the agent
//! presets, through the same code each sync leg records with. A `sync --locked`
//! afterward therefore finds every entry it needs. Inline MCP entries need no
//! fetch, so `lock` pins them too. An entry whose source left the config drops
//! out.
//!
//! For an asset the lock already holds, the entry is also the sync's record of
//! what it installed, so the sync legs judge "unchanged" by destination content
//! and a fresh entry keeps that record where the next sync could not re-verify
//! it: a remote source's moved hash is cleared, so the next sync refetches it,
//! and an MCP pack keeps the server names it was last merged with.
//!
//! Each configured plugin is pinned the same way, by the hash a sync records for
//! it, but a plugin entry is never dropped: it is also the record a sync judges
//! key ownership and Codex's install by, and prunes the key with. So an
//! existing entry keeps the settings files and Codex install it records and
//! moves only its hash and revision, a moved hash on a plugin Kasetto installed
//! in Codex is cleared so the next sync reinstalls it there, and a new entry
//! claims no settings file until a sync sets the key. The marketplace entries
//! record what Kasetto wrote into each tool's own files, which only a sync can
//! write, so `lock` carries them over and refreshes their revision pins.
//!
//! With `--upgrade-package <name>...` the re-resolve is restricted to sources
//! providing those assets (mirrors `sync --update <name>...`), and every other
//! source keeps the entries the lock already had for it. With `--check` the
//! resolved lock is compared against the on-disk lock and the command exits
//! non-zero on drift, never writing.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::colors::{ACCENT, ATTENTION, ERROR, RESET, SECONDARY, SUCCESS};
use crate::commands::Outcome;
use crate::commands::sync::{
    agent_lock_entries, command_lock_entries, inline_mcp_lock_asset, instruction_lock_entries,
    mcp_lock_entries, plugin_lock_entries,
};
use crate::error::{Result, err};
use crate::fsops::{
    hash_dir, join_dest_csv, load_config_any, now_unix, resolve_agent_targets,
    resolve_command_targets, resolve_destinations, resolve_instruction_targets,
    resolve_mcp_settings_targets, resolve_plugin_targets, scope_root, select_targets,
};
use crate::lock::{AssetEntry, LockFile, load_lock, save_lock};
use crate::model::{Config, INLINE_SOURCE, McpSpec, Scope, SkillEntry, SourceSpec, resolve_scope};
use crate::profile::read_skill_profile_from_dir;
use crate::source::{MaterializedSource, is_local_source, materialize_source};
use crate::ui::{eprint_error, print_json};

/// Kinds whose lock section `kst lock` rebuilds from a fresh resolve. Every
/// other kind (the plugin leg's) is carried over, with each configured plugin
/// pinned over it.
const PINNED_KINDS: [&str; 4] = ["command", "agent", "instructions", "mcp"];

pub(crate) struct LockOptions<'a> {
    pub config: Option<&'a str>,
    pub scope_override: Option<Scope>,
    pub as_json: bool,
    pub quiet: u8,
    /// `--check`: verify the lock matches the config without writing; exit 1 on drift.
    pub check: bool,
    /// `--upgrade-package <name>...`: restrict re-resolve to sources providing these assets.
    /// Empty means re-resolve every source (default).
    pub upgrade_only: Vec<String>,
}

pub(crate) fn run(opts: &LockOptions<'_>) -> Result<Outcome> {
    let started = Instant::now();
    let config_path = opts
        .config
        .map_or_else(crate::default_config_path, str::to_string);
    let (cfg, cfg_dir, _label) = load_config_any(&config_path)?;
    let scope = resolve_scope(opts.scope_override, Some(&cfg))?;
    let destinations = resolve_destinations(&cfg_dir, &cfg, scope)?;
    let root = scope_root(scope, &cfg_dir)?;

    let mut lock = load_lock(scope, &cfg_dir)?;
    let prev_skills = lock.skills.clone();
    let prev_assets = lock.assets.clone();

    // Decide per source whether to re-resolve (default) or carry over existing
    // entries from the on-disk lock (--upgrade-package excluded this source).
    // An MCP file answers to its stem too, and a plugin to its name without the
    // marketplace, as under `sync --update`
    let upgrade_active = |source_url: &str| -> bool {
        if opts.upgrade_only.is_empty() {
            return true;
        }
        let named = |name: &str| opts.upgrade_only.iter().any(|n| n == name);
        prev_skills
            .values()
            .any(|e| e.source == source_url && named(&e.skill))
            || prev_assets.values().any(|a| {
                a.source == source_url
                    && (named(&a.name)
                        || a.name.strip_suffix(".json").is_some_and(named)
                        || (a.kind == "plugin"
                            && a.name.split_once('@').is_some_and(|(p, _)| named(p))))
            })
    };

    // Rebuild the skills section from a fresh resolve (re-resolves moving refs,
    // like `sync --update`). Any source error aborts before writing
    let mut new_skills: BTreeMap<String, SkillEntry> = BTreeMap::new();
    for src in &cfg.skills {
        if !upgrade_active(&src.source) {
            for (id, entry) in prev_skills.iter().filter(|(_, e)| e.source == src.source) {
                new_skills.insert(id.clone(), entry.clone());
            }
            continue;
        }
        with_materialized(src, &cfg_dir, |materialized| {
            let (targets, broken) = select_targets(
                &src.skills,
                &materialized.available,
                &materialized.source_root,
            )?;
            if let Some(b) = broken.first() {
                return Err(err(format!(
                    "skill `{}` not found in {}",
                    b.name, src.source
                )));
            }
            for (name, dir) in targets {
                let hash = hash_dir(&dir)?;
                let (_, description) = read_skill_profile_from_dir(&dir, &name);
                new_skills.insert(
                    format!("{}::{}", src.source, name),
                    SkillEntry {
                        destination: join_dest_csv(&destinations, &name, &root),
                        hash,
                        skill: name.clone(),
                        description,
                        source: src.source.clone(),
                        source_revision: materialized.source_revision.clone(),
                        scope: Some(scope),
                    },
                );
            }
            Ok(())
        })?;
    }
    lock.skills = new_skills;

    lock.assets = pin_assets(&cfg, scope, &cfg_dir, &root, &prev_assets, &upgrade_active)?;
    refresh_plugin_revisions(&mut lock, &cfg);

    let skills_count = lock.skills.len();
    let asset_count = lock.assets.len();
    // Everything the lock now pins, not just skills: a config with MCP,
    // command, or instruction entries used to report only its skill count
    let item_count = skills_count + asset_count;
    let source_count = configured_source_count(&cfg);
    let plain = !crate::ui::color_stdout_enabled();

    if opts.check {
        let drift = diff_summary(&prev_skills, &prev_assets, &lock);
        if drift.is_empty() {
            if !opts.as_json && opts.quiet == 0 {
                print_audited(item_count, source_count, started.elapsed().as_millis());
            } else if opts.as_json {
                print_json(&serde_json::json!({
                    "check": "ok",
                    "skills": skills_count,
                    "assets": asset_count,
                    "items": item_count,
                    "sources": source_count,
                }))?;
            }
            return Ok(Outcome::Success);
        }
        if opts.as_json {
            let changes: Vec<_> = drift
                .iter()
                .map(|c| serde_json::json!({"status": c.status.label(), "id": c.id}))
                .collect();
            print_json(&serde_json::json!({
                "check": "drift",
                "changes": changes,
            }))?;
        } else {
            eprint_error(
                &format!(
                    "lock is out of date with the config ({} {} pending); run `kst lock` without --check",
                    drift.len(),
                    crate::ui::pluralize(drift.len(), "change", "changes"),
                ),
                plain,
            );
            if opts.quiet == 0 {
                for c in &drift {
                    eprintln!("  {}", c.render(plain));
                }
            }
        }
        // Drift is a verdict, not an error: `--check` did its job and reported
        // it. Returned rather than `process::exit`ed so `app::run` stays the
        // one place the process decides its exit code
        return Ok(Outcome::Failure);
    }

    let lock_path = save_lock(&mut lock, scope, &cfg_dir)?;

    if opts.quiet == 0 {
        if opts.as_json {
            print_json(&serde_json::json!({
                "skills": skills_count,
                "assets": asset_count,
                "items": item_count,
                "sources": source_count,
                "lock": lock_path.display().to_string(),
            }))?;
        } else {
            print_locked(item_count, source_count, started.elapsed().as_millis());
        }
    }
    Ok(Outcome::Success)
}

/// Distinct source URLs across every asset kind the lock resolves. Counting
/// only `cfg.skills` under-reported any config that also declares MCP, command,
/// or instruction sources, and a single repo shipping several kinds is one
/// source, not one per list.
fn configured_source_count(cfg: &Config) -> usize {
    let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    seen.extend(cfg.skills.iter().map(|s| s.source.as_str()));
    seen.extend(
        cfg.mcps
            .iter()
            .filter_map(McpSpec::as_source)
            .map(|s| s.source.as_str()),
    );
    seen.extend(cfg.commands.iter().map(|s| s.source.as_str()));
    seen.extend(cfg.instructions.iter().map(|s| s.source.as_str()));
    seen.extend(cfg.subagents.iter().map(|s| s.source.as_str()));
    seen.extend(cfg.plugins.iter().map(|s| s.source.as_str()));
    seen.len()
}

/// Run `f` on `spec` materialized into a fresh stage dir, then drop the stage.
fn with_materialized<T>(
    spec: &SourceSpec,
    cfg_dir: &Path,
    f: impl FnOnce(&MaterializedSource) -> Result<T>,
) -> Result<T> {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let stage = std::env::temp_dir().join(format!("kasetto-lock-{}-{seq}", now_unix()));
    let materialized = materialize_source(spec, cfg_dir, &stage)?;
    let result = f(&materialized);
    if let Some(cleanup) = &materialized.cleanup_dir {
        let _ = fs::remove_dir_all(cleanup);
    }
    result
}

/// The asset section being rebuilt, and what it is rebuilt from.
struct AssetPins<'a> {
    prev: &'a BTreeMap<String, AssetEntry>,
    cfg_dir: &'a Path,
    resolve: &'a dyn Fn(&str) -> bool,
    assets: BTreeMap<String, AssetEntry>,
}

impl AssetPins<'_> {
    /// Carry over what the lock had of `kind`, from `source` or from any source.
    fn keep(&mut self, kind: &str, source: Option<&str>) {
        for (id, a) in self.prev {
            if a.kind == kind && source.is_none_or(|s| a.source == s) {
                self.assets.insert(id.clone(), a.clone());
            }
        }
    }

    /// Pin the entries `entries` reads from `spec`'s fresh tree, or keep what
    /// the lock had for `spec` when the re-resolve leaves it out. Any error
    /// aborts the lock before it writes.
    fn pin(
        &mut self,
        kind: &str,
        spec: &SourceSpec,
        entries: impl FnOnce(&MaterializedSource) -> Result<Vec<(String, AssetEntry)>>,
    ) -> Result<()> {
        if (self.resolve)(&spec.source) {
            for (id, fresh) in with_materialized(spec, self.cfg_dir, entries)? {
                self.insert(id, fresh);
            }
        } else {
            self.keep(kind, Some(&spec.source));
        }
        Ok(())
    }

    /// Pin `fresh` over the entry the lock already holds for `id`, which is
    /// also a sync's record of what it installed there. So `fresh` replaces only
    /// what the next sync re-verifies:
    /// - A source a sync skips while its destinations look current (any but a
    ///   local path or an inline MCP) has a moved hash cleared, so the next sync
    ///   refetches instead of trusting content it never installed
    /// - An MCP pack keeps the server names it was merged with, so the next
    ///   sync can remove the ones the pack dropped
    fn insert(&mut self, id: String, mut fresh: AssetEntry) {
        if let Some(prev) = self.prev.get(&id) {
            if fresh.kind == "mcp" {
                fresh.destination.clone_from(&prev.destination);
            }
            // A plugin entry comes settled from its leg, since only Codex installs
            // its content (see `plugin_lock_entries`)
            if fresh.kind != "plugin"
                && fresh.hash != prev.hash
                && fresh.source != INLINE_SOURCE
                && !is_local_source(&fresh.source)
            {
                fresh.hash.clear();
            }
        }
        self.assets.insert(id, fresh);
    }
}

/// Rebuild the command, subagent, instruction, and MCP entries, each exactly
/// as a sync records it, and pin every configured plugin over the plugin
/// entries the lock already holds (see module docs).
fn pin_assets(
    cfg: &Config,
    scope: Scope,
    cfg_dir: &Path,
    root: &Path,
    prev: &BTreeMap<String, AssetEntry>,
    resolve: &dyn Fn(&str) -> bool,
) -> Result<BTreeMap<String, AssetEntry>> {
    let mut pins = AssetPins {
        prev,
        cfg_dir,
        resolve,
        assets: prev
            .iter()
            .filter(|(_, a)| !PINNED_KINDS.contains(&a.kind.as_str()))
            .map(|(id, a)| (id.clone(), a.clone()))
            .collect(),
    };

    // With `commands:` or `agents:` set and no agent to take them, a sync leaves
    // every entry of that kind as it stands, so the lock does too
    let targets = resolve_command_targets(cfg, scope, cfg_dir)?;
    if targets.is_empty() {
        if !cfg.commands.is_empty() {
            pins.keep("command", None);
        }
    } else {
        for src in &cfg.commands {
            pins.pin("command", &src.as_source_spec(), |m| {
                command_lock_entries(src, &m.source_root, &m.source_revision, &targets, root)
            })?;
        }
    }

    let targets = resolve_agent_targets(cfg, scope, cfg_dir)?;
    if targets.is_empty() {
        if !cfg.subagents.is_empty() {
            pins.keep("agent", None);
        }
    } else {
        for src in &cfg.subagents {
            pins.pin("agent", &src.as_source_spec(), |m| {
                agent_lock_entries(src, &m.source_root, &m.source_revision, &targets, root)
            })?;
        }
    }

    // A sync with no target for instructions or MCPs prunes that kind entirely
    let targets = resolve_instruction_targets(cfg, scope, cfg_dir)?;
    if !targets.is_empty() {
        for src in &cfg.instructions {
            pins.pin("instructions", &src.as_source_spec(), |m| {
                instruction_lock_entries(src, &m.source_root, &m.source_revision, &targets, root)
            })?;
        }
    }

    if !resolve_mcp_settings_targets(cfg, scope, cfg_dir)?.is_empty() {
        for spec in &cfg.mcps {
            match spec {
                McpSpec::Inline(inline) => {
                    let (id, entry) = inline_mcp_lock_asset(inline)?;
                    pins.insert(id, entry);
                }
                McpSpec::Source(src) => pins.pin("mcp", &src.as_source_spec(), |m| {
                    mcp_lock_entries(src, &m.source_root, &m.source_revision)
                })?,
            }
        }
    }

    let targets = resolve_plugin_targets(cfg, scope, cfg_dir)?;
    if !targets.is_empty() {
        for src in &cfg.plugins {
            pins.pin("plugin", &src.as_source_spec(), |m| {
                plugin_lock_entries(
                    src,
                    &m.source_root,
                    &m.source_revision,
                    &targets,
                    root,
                    prev,
                )
            })?;
        }
    }
    Ok(pins.assets)
}

/// Refresh the resolved revision pin on the plugin and marketplace entries
/// `kst lock` carries over (see module docs) to match the current config. A
/// plugin pinned this run already carries it.
pub(crate) fn refresh_plugin_revisions(lock: &mut LockFile, cfg: &Config) {
    let rev_by_source: HashMap<&str, String> = cfg
        .plugins
        .iter()
        .map(|p| (p.source.as_str(), p.as_source_spec().expected_revision()))
        .collect();
    for asset in lock.assets.values_mut() {
        if PINNED_KINDS.contains(&asset.kind.as_str()) {
            continue;
        }
        if let Some(rev) = rev_by_source.get(asset.source.as_str()) {
            // A moved ref clears the content hash of a plugin not pinned this run
            // (one pinned this run already carries the ref): the empty hash is what
            // makes the next sync fetch the new ref instead of trusting a pin whose
            // content it never saw
            if asset.source_revision != *rev {
                asset.source_revision = rev.clone();
                // A marketplace hash is the entry Kasetto wrote into the tool's own
                // file, which still holds the old ref: it proves ownership, so the
                // next sync updates the entry instead of calling it hand-declared
                if !matches!(
                    asset.kind.as_str(),
                    "plugin-marketplace" | "codex-marketplace"
                ) {
                    asset.hash.clear();
                }
            }
        }
    }
}

/// One change between the previous lock snapshot and the freshly resolved one.
struct Drift {
    status: DriftStatus,
    id: String,
}

#[derive(Clone, Copy)]
enum DriftStatus {
    Added,
    Removed,
    Updated,
}

impl DriftStatus {
    fn label(self) -> &'static str {
        match self {
            DriftStatus::Added => "added",
            DriftStatus::Removed => "removed",
            DriftStatus::Updated => "updated",
        }
    }

    /// Glyph + color matching the operational sync dialect: `+` SUCCESS,
    /// `−` (U+2212) ERROR, `↑` ATTENTION. Plain mode drops the ANSI.
    fn glyph(self, plain: bool) -> String {
        let (g, color) = match self {
            DriftStatus::Added => ("+", SUCCESS),
            DriftStatus::Removed => ("\u{2212}", ERROR),
            DriftStatus::Updated => ("\u{2191}", ATTENTION),
        };
        if plain {
            g.to_string()
        } else {
            format!("{color}{g}{RESET}")
        }
    }
}

impl Drift {
    fn render(&self, plain: bool) -> String {
        format!("{} {}", self.status.glyph(plain), self.id)
    }
}

/// Compare the rebuilt lock against the previous on-disk snapshot. Order is
/// deterministic via BTreeMap iteration.
fn diff_summary(
    prev_skills: &BTreeMap<String, SkillEntry>,
    prev_assets: &BTreeMap<String, AssetEntry>,
    next: &LockFile,
) -> Vec<Drift> {
    let mut out = Vec::new();
    for (id, prev) in prev_skills {
        match next.skills.get(id) {
            None => out.push(Drift {
                status: DriftStatus::Removed,
                id: id.clone(),
            }),
            Some(now) if now.hash != prev.hash || now.source_revision != prev.source_revision => {
                out.push(Drift {
                    status: DriftStatus::Updated,
                    id: id.clone(),
                });
            }
            _ => {}
        }
    }
    for id in next.skills.keys() {
        if !prev_skills.contains_key(id) {
            out.push(Drift {
                status: DriftStatus::Added,
                id: id.clone(),
            });
        }
    }
    for (id, prev) in prev_assets {
        match next.assets.get(id) {
            None => out.push(Drift {
                status: DriftStatus::Removed,
                id: id.clone(),
            }),
            Some(now) if now.hash != prev.hash || now.source_revision != prev.source_revision => {
                out.push(Drift {
                    status: DriftStatus::Updated,
                    id: id.clone(),
                });
            }
            _ => {}
        }
    }
    for id in next.assets.keys() {
        if !prev_assets.contains_key(id) {
            out.push(Drift {
                status: DriftStatus::Added,
                id: id.clone(),
            });
        }
    }
    out
}

/// Past-tense summary verb in sync rhythm: green `Locked`, default-fg count,
/// dim source tail + timing. No chip strip (nothing was installed).
fn print_locked(items: usize, sources: usize, elapsed_ms: u128) {
    let plural = if items == 1 { "item" } else { "items" };
    let src_plural = if sources == 1 { "source" } else { "sources" };
    if crate::ui::color_stdout_enabled() {
        println!(
            "{SUCCESS}{ACCENT}Locked{RESET} {items} {plural}{SECONDARY} from {sources} {src_plural} in {elapsed_ms}ms{RESET}"
        );
    } else {
        println!("Locked {items} {plural} from {sources} {src_plural} in {elapsed_ms}ms");
    }
}

/// `--check` no-drift summary: uv-style `Audited` verb so users know the lock
/// was inspected against the config without being written.
fn print_audited(items: usize, sources: usize, elapsed_ms: u128) {
    let plural = if items == 1 { "item" } else { "items" };
    let src_plural = if sources == 1 { "source" } else { "sources" };
    if crate::ui::color_stdout_enabled() {
        println!(
            "{SUCCESS}{ACCENT}Audited{RESET} {items} {plural}{SECONDARY} from {sources} {src_plural} in {elapsed_ms}ms{RESET}"
        );
    } else {
        println!("Audited {items} {plural} from {sources} {src_plural} in {elapsed_ms}ms");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A repo shipping several asset kinds is one source, and sources declared
    /// only under `mcps`/`commands`/`instructions`/`agents` still count. Previously the
    /// tally was `cfg.skills.len()`, which missed both.
    #[test]
    fn source_count_dedupes_and_spans_every_kind() {
        let cfg: Config = serde_yaml::from_str(
            r#"
skills:
  - source: https://example.com/one
    skills: "*"
mcps:
  - source: https://example.com/one
    mcps: "*"
  - source: https://example.com/two
    mcps: "*"
commands:
  - source: https://example.com/three
    commands: "*"
instructions:
  - source: https://example.com/four
    instructions: "*"
agents:
  - source: https://example.com/five
    agents: "*"
  - source: https://example.com/one
    agents: "*"
"#,
        )
        .expect("config parses");
        // one through five: the repeated `one` counts once
        assert_eq!(configured_source_count(&cfg), 5);
    }

    #[test]
    fn lock_pins_inline_mcps_and_check_reports_changed_definitions() {
        let project = crate::fsops::temp_dir("kasetto-lock-inline");
        fs::create_dir_all(&project).unwrap();
        let config = project.join("kasetto.yaml");
        let write_config = |url: &str| {
            let yaml = format!(
                "scope: project\nagent: claude-code\nmcps:\n\
                 - name: laptop\n  servers: {{gitea: {{url: '{url}'}}}}\n"
            );
            fs::write(&config, yaml).unwrap();
        };
        let lock = |check| {
            run(&LockOptions {
                config: config.to_str(),
                scope_override: None,
                as_json: false,
                quiet: 1,
                check,
                upgrade_only: Vec::new(),
            })
            .unwrap()
        };

        write_config("https://example.com/mcp");
        assert_eq!(lock(true), Outcome::Failure);
        assert_eq!(lock(false), Outcome::Success);
        let pinned = &load_lock(Scope::Project, &project).unwrap().assets["mcp::<inline>::laptop"];
        assert_eq!(pinned.destination, "gitea");
        assert_eq!(lock(true), Outcome::Success);

        write_config("https://example.com/v2");
        assert_eq!(lock(true), Outcome::Failure);
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn refresh_repins_plugin_assets_and_marketplace_to_the_configured_ref() {
        let cfg: Config = serde_yaml::from_str(
            "plugins:\n  - source: https://example.com/plugins\n    ref: v2\n    plugins: [pstack]\n",
        )
        .expect("config parses");
        let mut lock = LockFile::default();
        for (id, kind, name) in [
            (
                "plugin::https://example.com/plugins::pstack",
                "plugin",
                "pstack@m",
            ),
            (
                "plugin-marketplace::https://example.com/plugins",
                "plugin-marketplace",
                "m",
            ),
            (
                "codex-marketplace::https://example.com/plugins",
                "codex-marketplace",
                "m",
            ),
        ] {
            lock.save_tracked_asset(
                id,
                AssetEntry {
                    kind: kind.into(),
                    name: name.into(),
                    hash: "h".into(),
                    source: "https://example.com/plugins".into(),
                    destination: ".claude/settings.json".into(),
                    source_revision: "ref:v1".into(),
                    has_secrets: false,
                },
            );
        }
        refresh_plugin_revisions(&mut lock, &cfg);
        for a in lock.assets.values() {
            assert_eq!(a.source_revision, "ref:v2");
            // A marketplace hash proves ownership of what the tool's file declares,
            // so it survives the repin; only content hashes are cleared
            assert_eq!(a.hash.is_empty(), a.kind == "plugin", "{}", a.kind);
        }
        assert_eq!(configured_source_count(&cfg), 1);
    }

    /// One asset kind as a local source ships it: its config section, the
    /// `kst add` flag value naming it, its file in the source, and where Claude
    /// Code gets it in a project.
    struct Kind {
        section: &'static str,
        name: &'static str,
        file: &'static str,
        installed: &'static str,
    }

    const KINDS: [Kind; 4] = [
        Kind {
            section: "commands",
            name: "tidy",
            file: "commands/tidy.md",
            installed: ".claude/commands/tidy.md",
        },
        Kind {
            section: "agents",
            name: "reviewer",
            file: "agents/reviewer.md",
            installed: ".claude/agents/reviewer.md",
        },
        Kind {
            section: "instructions",
            name: "style",
            file: "instructions/style.md",
            installed: "CLAUDE.md",
        },
        Kind {
            section: "mcps",
            name: "github",
            file: "mcps/github.json",
            installed: ".mcp.json",
        },
    ];

    impl Kind {
        /// The file's content at `version`, carrying a marker unique to both.
        fn body(&self, version: &str) -> String {
            let marker = format!("{}-{version}", self.name);
            match self.section {
                // A server's name, since a sync never overwrites a server it merged
                "mcps" => format!(r#"{{"mcpServers":{{"{marker}":{{"command":"gh"}}}}}}"#),
                "agents" => format!("---\nname: reviewer\ndescription: reviews\n---\n{marker}\n"),
                _ => format!("---\ndescription: {}\n---\n{marker}\n", self.name),
            }
        }

        fn write_source(&self, pack: &Path, version: &str) {
            let path = pack.join(self.file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, self.body(version)).unwrap();
        }

        fn installed_has(&self, project: &Path, version: &str) -> bool {
            fs::read_to_string(project.join(self.installed))
                .is_ok_and(|t| t.contains(&format!("{}-{version}", self.name)))
        }
    }

    /// A project-scope Claude Code config, and a local `pack` source holding
    /// `kind` at v1 that the config selects with `"*"` when `select` is set.
    fn project_with(kind: &Kind, select: bool) -> (PathBuf, PathBuf, PathBuf) {
        let project = crate::fsops::temp_dir("kasetto-lock-kind");
        let pack = project.join("pack");
        kind.write_source(&pack, "v1");
        let config = project.join("kasetto.yaml");
        let mut yaml = "scope: project\nagent: claude-code\n".to_string();
        if select {
            yaml.push_str(&format!(
                "{0}:\n  - source: {1}\n    {0}: \"*\"\n",
                kind.section,
                pack.display()
            ));
        }
        fs::write(&config, yaml).unwrap();
        (project, pack, config)
    }

    fn lock_with(config: &Path, check: bool, upgrade_only: &[&str]) -> Outcome {
        run(&LockOptions {
            config: config.to_str(),
            scope_override: None,
            as_json: false,
            quiet: 1,
            check,
            upgrade_only: upgrade_only.iter().map(|s| s.to_string()).collect(),
        })
        .unwrap()
    }

    /// `sync --locked`, asserting it installs from the lock as it stands: no
    /// failure, and the lock comes back byte for byte, so every entry `kst lock`
    /// wrote is exactly the one the sync records.
    fn sync_locked_keeps_lock(project: &Path, config: &Path, label: &str) {
        let lock_path = project.join("kasetto.lock");
        let before = fs::read_to_string(&lock_path).unwrap();
        let (summary, actions) = crate::commands::sync::run_for_test(config, true, false).unwrap();
        assert_eq!(
            (summary.failed, summary.broken),
            (0, 0),
            "{label}: {actions:?}"
        );
        assert_eq!(fs::read_to_string(&lock_path).unwrap(), before, "{label}");
    }

    #[test]
    fn lock_repins_an_edited_local_source_of_every_kind() {
        for kind in &KINDS {
            let (project, pack, config) = project_with(kind, true);
            let (summary, _) = crate::commands::sync::run_for_test(&config, false, false).unwrap();
            assert_eq!(summary.installed, 1, "{}", kind.section);
            assert_eq!(lock_with(&config, true, &[]), Outcome::Success);

            kind.write_source(&pack, "v2");
            let (refused, _) = crate::commands::sync::run_for_test(&config, true, false).unwrap();
            assert_eq!(refused.failed, 1, "{}", kind.section);
            assert_eq!(
                lock_with(&config, true, &[]),
                Outcome::Failure,
                "{}: an edited source is drift",
                kind.section
            );

            assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
            assert_eq!(lock_with(&config, true, &[]), Outcome::Success);
            let (summary, actions) =
                crate::commands::sync::run_for_test(&config, true, false).unwrap();
            assert_eq!(
                (summary.updated, summary.failed, summary.broken),
                (1, 0, 0),
                "{}: {actions:?}",
                kind.section
            );
            assert!(kind.installed_has(&project, "v2"), "{}", kind.section);
            assert!(!kind.installed_has(&project, "v1"), "{}", kind.section);
            assert_eq!(lock_with(&config, true, &[]), Outcome::Success);
            fs::remove_dir_all(project).unwrap();
        }
    }

    /// A pack that drops a server, repinned by `kst lock`, still has that server
    /// removed by `sync --locked`, though every server it keeps is present.
    #[test]
    fn sync_locked_removes_a_server_the_repinned_pack_dropped() {
        let kind = &KINDS[3];
        let (project, pack, config) = project_with(kind, true);
        let write_pack = |servers: &str| {
            fs::write(
                pack.join(kind.file),
                format!(r#"{{"mcpServers":{{{servers}}}}}"#),
            )
            .unwrap();
        };
        write_pack(r#""kept":{"command":"a"},"gone":{"command":"b"}"#);
        crate::commands::sync::run_for_test(&config, false, false).unwrap();

        write_pack(r#""kept":{"command":"a"}"#);
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        let (summary, _) = crate::commands::sync::run_for_test(&config, true, false).unwrap();
        assert_eq!((summary.failed, summary.removed), (0, 1));
        let servers = fs::read_to_string(project.join(kind.installed)).unwrap();
        assert!(
            servers.contains("kept") && !servers.contains("gone"),
            "{servers}"
        );
        assert_eq!(lock_with(&config, true, &[]), Outcome::Success);
        fs::remove_dir_all(project).unwrap();
    }

    /// A lock entry is also a sync's record of what it installed, so a fresh
    /// entry replaces only what the next sync re-verifies.
    #[test]
    fn repin_clears_a_moved_remote_hash_and_keeps_merged_mcp_names() {
        let entry =
            |kind: &str, source: &str, hash: &str, destination: &str, rev: &str| AssetEntry {
                kind: kind.into(),
                name: "x".into(),
                hash: hash.into(),
                source: source.into(),
                destination: destination.into(),
                source_revision: rev.into(),
                has_secrets: false,
            };
        let remote = "https://example.com/pack";
        let local = "/abs/pack";
        let prev: BTreeMap<String, AssetEntry> = [
            (
                "agent::remote",
                entry("agent", remote, "h1", "a.md", "ref:v1"),
            ),
            (
                "agent::same",
                entry("agent", remote, "h1", "a.md", "ref:v1"),
            ),
            ("agent::local", entry("agent", local, "h1", "a.md", "local")),
            ("mcp::remote", entry("mcp", remote, "h1", "a,b", "ref:v1")),
            (
                "mcp::inline",
                entry("mcp", INLINE_SOURCE, "h1", "a,b", INLINE_SOURCE),
            ),
        ]
        .into_iter()
        .map(|(id, e)| (id.to_string(), e))
        .collect();
        let mut pins = AssetPins {
            prev: &prev,
            cfg_dir: Path::new("."),
            resolve: &|_| true,
            assets: BTreeMap::new(),
        };
        for (id, source, hash, rev) in [
            ("agent::remote", remote, "h2", "ref:v2"),
            ("agent::same", remote, "h1", "ref:v2"),
            ("agent::local", local, "h2", "local"),
            ("agent::new", remote, "h2", "ref:v2"),
            ("mcp::remote", remote, "h2", "ref:v2"),
            ("mcp::inline", INLINE_SOURCE, "h2", INLINE_SOURCE),
        ] {
            let kind = id.split("::").next().unwrap();
            pins.insert(id.to_string(), entry(kind, source, hash, "b", rev));
        }
        let pinned = |id: &str| {
            let e = &pins.assets[id];
            (
                e.hash.as_str(),
                e.destination.as_str(),
                e.source_revision.as_str(),
            )
        };
        // Never installed at v2, so the next sync must refetch it
        assert_eq!(pinned("agent::remote"), ("", "b", "ref:v2"));
        assert_eq!(pinned("agent::same"), ("h1", "b", "ref:v2"));
        // A sync reads a local path itself and compares what it installed
        assert_eq!(pinned("agent::local"), ("h2", "b", "local"));
        assert_eq!(pinned("agent::new"), ("h2", "b", "ref:v2"));
        assert_eq!(pinned("mcp::remote"), ("", "a,b", "ref:v2"));
        assert_eq!(pinned("mcp::inline"), ("h2", "a,b", INLINE_SOURCE));
    }

    /// The workflow `kst add --no-sync --locked` recommends: add, `kst lock`,
    /// then `kst sync --locked` installs offline.
    #[test]
    fn lock_pins_a_newly_added_source_of_every_kind_for_sync_locked() {
        for kind in &KINDS {
            let (project, pack, config) = project_with(kind, false);
            let names = [kind.name.to_string()];
            let named = |section: &str| {
                if kind.section == section {
                    &names[..]
                } else {
                    &[]
                }
            };
            let added = crate::commands::add::run(&crate::commands::add::AddOptions {
                source: &pack.to_string_lossy(),
                skills: &[],
                mcps: named("mcps"),
                commands: named("commands"),
                instructions: named("instructions"),
                agents: named("agents"),
                plugins: &[],
                git_ref: None,
                branch: None,
                sub_dir: None,
                config: config.to_str(),
                scope_override: None,
                no_verify: true,
                no_sync: true,
                dry_run: false,
                locked: true,
                as_json: false,
                quiet: 1,
                plain: true,
            })
            .unwrap();
            assert_eq!(added, Outcome::Success);

            assert_eq!(
                lock_with(&config, true, &[]),
                Outcome::Failure,
                "{}: a new source is drift",
                kind.section
            );
            assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
            let lock = load_lock(Scope::Project, &project).unwrap();
            let kinds: Vec<&str> = lock.assets.values().map(|a| a.kind.as_str()).collect();
            assert_eq!(kinds.len(), 1, "{}: {kinds:?}", kind.section);
            assert!(!lock.assets.values().any(|a| a.hash.is_empty()));

            sync_locked_keeps_lock(&project, &config, kind.section);
            assert!(kind.installed_has(&project, "v1"), "{}", kind.section);
            fs::remove_dir_all(project).unwrap();
        }
    }

    #[test]
    fn lock_drops_assets_whose_source_left_the_config() {
        let kind = &KINDS[0];
        let (project, _pack, config) = project_with(kind, true);
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        assert_eq!(load_lock(Scope::Project, &project).unwrap().assets.len(), 1);

        fs::write(&config, "scope: project\nagent: claude-code\n").unwrap();
        assert_eq!(lock_with(&config, true, &[]), Outcome::Failure);
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        assert!(
            load_lock(Scope::Project, &project)
                .unwrap()
                .assets
                .is_empty()
        );
        fs::remove_dir_all(project).unwrap();
    }

    /// `--upgrade-package` re-resolves only the sources providing the named
    /// assets and carries every other entry over as the lock had it.
    #[test]
    fn upgrade_package_rehashes_only_the_named_asset_source() {
        let kind = &KINDS[0];
        let (project, pack, config) = project_with(kind, true);
        let other = project.join("other");
        fs::create_dir_all(other.join("commands")).unwrap();
        fs::write(other.join("commands/ship.md"), "ship-v1\n").unwrap();
        let mut yaml = fs::read_to_string(&config).unwrap();
        yaml.push_str(&format!(
            "  - source: {}\n    commands: \"*\"\n",
            other.display()
        ));
        fs::write(&config, yaml).unwrap();
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        let before = load_lock(Scope::Project, &project).unwrap().assets;

        kind.write_source(&pack, "v2");
        fs::write(other.join("commands/ship.md"), "ship-v2\n").unwrap();
        assert_eq!(lock_with(&config, false, &["ship"]), Outcome::Success);
        let after = load_lock(Scope::Project, &project).unwrap().assets;
        let hash = |assets: &BTreeMap<String, AssetEntry>, name: &str| {
            assets
                .values()
                .find(|a| a.name == name)
                .unwrap()
                .hash
                .clone()
        };
        assert_eq!(hash(&after, "tidy"), hash(&before, "tidy"));
        assert_ne!(hash(&after, "ship"), hash(&before, "ship"));
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn source_count_is_zero_for_empty_config() {
        let cfg: Config = serde_yaml::from_str("{}").expect("config parses");
        assert_eq!(configured_source_count(&cfg), 0);
    }

    const PLUGIN_ID: &str = "pstack@local-mkt";

    /// A local marketplace at `pack` whose plugin `pstack` holds `version`.
    fn write_marketplace(pack: &Path, version: &str) {
        let plugin = pack.join("plugins/pstack");
        fs::create_dir_all(pack.join(".claude-plugin")).unwrap();
        fs::create_dir_all(plugin.join(".claude-plugin")).unwrap();
        fs::write(
            pack.join(".claude-plugin/marketplace.json"),
            r#"{"name":"local-mkt","owner":{"name":"me"},"plugins":[{"name":"pstack","source":"./plugins/pstack"}]}"#,
        )
        .unwrap();
        fs::write(
            plugin.join(".claude-plugin/plugin.json"),
            r#"{"name":"pstack"}"#,
        )
        .unwrap();
        fs::write(plugin.join("README.md"), version).unwrap();
    }

    /// A project-scope Claude Code config beside a v1 marketplace `pack`, which
    /// it enables `pstack` from when `enable` is set.
    fn project_with_plugin(enable: bool) -> (PathBuf, PathBuf, PathBuf) {
        let project = crate::fsops::temp_dir("kasetto-lock-plugin");
        let pack = project.join("pack");
        write_marketplace(&pack, "v1");
        let config = project.join("kasetto.yaml");
        let mut yaml = "scope: project\nagent: claude-code\n".to_string();
        if enable {
            yaml.push_str(&format!(
                "plugins:\n  - source: {}\n    plugins: [pstack]\n",
                pack.display()
            ));
        }
        fs::write(&config, yaml).unwrap();
        (project, pack, config)
    }

    fn plugin_entry(project: &Path) -> AssetEntry {
        let lock = load_lock(Scope::Project, project).unwrap();
        let mut plugins = lock.assets.into_values().filter(|a| a.kind == "plugin");
        let entry = plugins.next().unwrap();
        assert!(plugins.next().is_none());
        entry
    }

    fn enabled(project: &Path) -> Option<serde_json::Value> {
        let text = fs::read_to_string(project.join(".claude/settings.json")).ok()?;
        let settings: serde_json::Value = serde_json::from_str(&text).ok()?;
        settings["enabledPlugins"].get(PLUGIN_ID).cloned()
    }

    fn add_plugin(pack: &Path, config: &Path) {
        let added = crate::commands::add::run(&crate::commands::add::AddOptions {
            source: &pack.to_string_lossy(),
            skills: &[],
            mcps: &[],
            commands: &[],
            instructions: &[],
            agents: &[],
            plugins: &["pstack".to_string()],
            git_ref: None,
            branch: None,
            sub_dir: None,
            config: config.to_str(),
            scope_override: None,
            no_verify: true,
            no_sync: true,
            dry_run: false,
            locked: true,
            as_json: false,
            quiet: 1,
            plain: true,
        })
        .unwrap();
        assert_eq!(added, Outcome::Success);
    }

    #[test]
    fn lock_repins_an_edited_local_plugin() {
        let (project, pack, config) = project_with_plugin(true);
        let (summary, _) = crate::commands::sync::run_for_test(&config, false, false).unwrap();
        assert_eq!(summary.installed, 1);
        let recorded = plugin_entry(&project);

        write_marketplace(&pack, "v2");
        let (refused, _) = crate::commands::sync::run_for_test(&config, true, false).unwrap();
        assert_eq!(refused.failed, 1);
        assert_eq!(lock_with(&config, true, &[]), Outcome::Failure);
        // `--upgrade-package` names a plugin without its marketplace
        assert_eq!(lock_with(&config, false, &["other"]), Outcome::Success);
        assert_eq!(plugin_entry(&project).hash, recorded.hash);
        assert_eq!(lock_with(&config, false, &["pstack"]), Outcome::Success);
        assert_eq!(lock_with(&config, true, &[]), Outcome::Success);

        // Only the hash moves: the settings file it set the key in stays its own
        let pinned = plugin_entry(&project);
        assert_ne!(pinned.hash, recorded.hash);
        assert_eq!(pinned.destination, recorded.destination);
        sync_locked_keeps_lock(&project, &config, "plugins");
        assert_eq!(enabled(&project), Some(serde_json::Value::Bool(true)));
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn lock_pins_a_newly_added_plugin_for_sync_locked() {
        let (project, pack, config) = project_with_plugin(false);
        add_plugin(&pack, &config);
        assert_eq!(lock_with(&config, true, &[]), Outcome::Failure);
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        let pinned = plugin_entry(&project);
        assert!(!pinned.hash.is_empty());
        assert_eq!(pinned.destination, "");

        let (summary, actions) = crate::commands::sync::run_for_test(&config, true, false).unwrap();
        assert_eq!((summary.failed, summary.broken), (0, 0), "{actions:?}");
        assert_eq!(enabled(&project), Some(serde_json::Value::Bool(true)));
        // The sync records the settings file it set the key in, and nothing else
        let recorded = plugin_entry(&project);
        assert_eq!(recorded.destination, ".claude/settings.json");
        assert_eq!(recorded.hash, pinned.hash);
        assert_eq!(lock_with(&config, true, &[]), Outcome::Success);
        fs::remove_dir_all(project).unwrap();
    }

    /// A key the user sets before the first sync stays theirs: the entry `kst
    /// lock` pins claims no settings file, so a hand `false` is never flipped.
    #[test]
    fn lock_claims_no_plugin_key_before_a_sync() {
        let (project, pack, config) = project_with_plugin(false);
        add_plugin(&pack, &config);
        assert_eq!(lock_with(&config, false, &[]), Outcome::Success);
        fs::create_dir_all(project.join(".claude")).unwrap();
        fs::write(
            project.join(".claude/settings.json"),
            format!(r#"{{"enabledPlugins":{{"{PLUGIN_ID}":false}}}}"#),
        )
        .unwrap();

        let (summary, _) = crate::commands::sync::run_for_test(&config, true, false).unwrap();
        assert_eq!(summary.broken, 1);
        assert_eq!(enabled(&project), Some(serde_json::Value::Bool(false)));
        fs::remove_dir_all(project).unwrap();
    }

    /// Codex's install is the one plugin install a sync runs, and the lock hash
    /// is its record, so a repin clears a moved hash only where Kasetto
    /// installed the plugin in Codex.
    #[test]
    fn plugin_repin_clears_a_moved_hash_only_for_a_codex_install() {
        let (project, pack, config) = project_with_plugin(true);
        let (cfg, _, _) = load_config_any(&config.to_string_lossy()).unwrap();
        let src = &cfg.plugins[0];
        let targets = [
            crate::model::PluginTarget::Settings {
                path: project.join(".claude/settings.json"),
            },
            crate::model::PluginTarget::Codex {
                config: project.join("codex/config.toml"),
            },
        ];
        let id = format!("plugin::{}::pstack", src.source);
        let pin = |prev: &BTreeMap<String, AssetEntry>| {
            let entries =
                plugin_lock_entries(src, &pack, "local", &targets, &project, prev).unwrap();
            assert_eq!(entries.len(), 1);
            entries.into_iter().next().unwrap().1
        };
        let fresh = pin(&BTreeMap::new());
        assert_eq!(
            (fresh.name.as_str(), fresh.destination.as_str()),
            (PLUGIN_ID, "")
        );

        let recorded = |hash: &str, destination: &str| {
            let entry = AssetEntry {
                kind: "plugin".into(),
                name: "pstack@renamed".into(),
                hash: hash.into(),
                source: src.source.clone(),
                destination: destination.into(),
                source_revision: "local".into(),
                has_secrets: false,
            };
            BTreeMap::from([(id.clone(), entry)])
        };
        let both = ".claude/settings.json,codex/config.toml";
        let in_codex = pin(&recorded("old", both));
        assert_eq!(
            (
                in_codex.hash.as_str(),
                in_codex.name.as_str(),
                in_codex.destination.as_str()
            ),
            ("", "pstack@renamed", both)
        );
        assert_eq!(pin(&recorded(&fresh.hash, both)).hash, fresh.hash);
        let settings_only = pin(&recorded("old", ".claude/settings.json"));
        assert_eq!(
            (settings_only.hash, settings_only.destination.as_str()),
            (fresh.hash, ".claude/settings.json")
        );
        fs::remove_dir_all(project).unwrap();
    }
}
