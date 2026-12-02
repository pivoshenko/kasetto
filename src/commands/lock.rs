//! Module that contains `kasetto lock`, which resolves and pins the config into `kasetto.lock` without
//! installing to destinations.
//!
//! Skills are materialized and hashed from the source tree. Because a skill is
//! installed as a verbatim recursive copy, that source-tree hash equals the
//! hash a later `sync` computes at the destination, so the lock is immediately
//! offline-ready (`sync --locked` works with zero fetches afterward).
//!
//! Source-based MCP, command, instruction, agent, and plugin assets cannot be hashed without
//! applying their merge / transform, so `lock` only refreshes their resolved
//! revision pins. A moved pin clears the content hash, so the next real `sync`
//! refetches and fills it in instead of trusting content it never saw. Inline
//! MCP entries need no fetch, so `lock` pins them fully.
//!
//! With `--upgrade-package <name>...` the re-resolve is restricted to sources
//! providing those skills (mirrors `sync --update <name>...`). With `--check`
//! the resolved lock is compared against the on-disk lock and the command
//! exits non-zero on drift, never writing.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::Instant;

use crate::colors::{ACCENT, ATTENTION, ERROR, RESET, SECONDARY, SUCCESS};
use crate::commands::Outcome;
use crate::commands::sync::inline_mcp_lock_asset;
use crate::error::{Result, err};
use crate::fsops::{
    hash_dir, join_dest_csv, load_config_any, now_unix, resolve_destinations,
    resolve_mcp_settings_targets, scope_root, select_targets,
};
use crate::lock::{LockFile, load_lock, save_lock};
use crate::model::{Config, McpSpec, Scope, SkillEntry, resolve_scope};
use crate::profile::read_skill_profile_from_dir;
use crate::source::materialize_source;
use crate::ui::{eprint_error, print_json};

pub(crate) struct LockOptions<'a> {
    pub config: Option<&'a str>,
    pub scope_override: Option<Scope>,
    pub as_json: bool,
    pub quiet: u8,
    /// `--check`: verify the lock matches the config without writing; exit 1 on drift.
    pub check: bool,
    /// `--upgrade-package <name>...`: restrict re-resolve to sources providing these skills.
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
    // entries from the on-disk lock (--upgrade-package excluded this source)
    let upgrade_active = |source_url: &str| -> bool {
        if opts.upgrade_only.is_empty() {
            return true;
        }
        prev_skills
            .values()
            .any(|e| e.source == source_url && opts.upgrade_only.contains(&e.skill))
    };

    // Rebuild the skills section from a fresh resolve (re-resolves moving refs,
    // like `sync --update`). Any source error aborts before writing
    let mut new_skills: BTreeMap<String, SkillEntry> = BTreeMap::new();
    for (i, src) in cfg.skills.iter().enumerate() {
        if !upgrade_active(&src.source) {
            for (id, entry) in prev_skills.iter().filter(|(_, e)| e.source == src.source) {
                new_skills.insert(id.clone(), entry.clone());
            }
            continue;
        }
        let stage = std::env::temp_dir().join(format!("kasetto-lock-{}-{}", now_unix(), i));
        let materialized = materialize_source(src, &cfg_dir, &stage)?;
        let select = select_targets(
            &src.skills,
            &materialized.available,
            &materialized.source_root,
        );

        let result = select.and_then(|(targets, broken)| {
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
        });

        if let Some(cleanup) = materialized.cleanup_dir {
            let _ = fs::remove_dir_all(cleanup);
        }
        result?;
    }
    lock.skills = new_skills;

    refresh_asset_revisions(&mut lock, &cfg);
    pin_inline_mcps(&mut lock, &cfg, scope, &cfg_dir)?;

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

/// Refresh the resolved revision pin on already-tracked MCP, command,
/// instruction, agent, and plugin assets to match the current config. No content hash is
/// recomputed (see module docs).
pub(crate) fn refresh_asset_revisions(lock: &mut LockFile, cfg: &Config) {
    let mut rev_by_source: HashMap<String, String> = HashMap::new();
    for m in cfg.mcps.iter().filter_map(McpSpec::as_source) {
        rev_by_source.insert(m.source.clone(), m.as_source_spec().expected_revision());
    }
    for c in &cfg.commands {
        rev_by_source.insert(c.source.clone(), c.as_source_spec().expected_revision());
    }
    for r in &cfg.instructions {
        rev_by_source.insert(r.source.clone(), r.as_source_spec().expected_revision());
    }
    for a in &cfg.subagents {
        rev_by_source.insert(a.source.clone(), a.as_source_spec().expected_revision());
    }
    for p in &cfg.plugins {
        rev_by_source.insert(p.source.clone(), p.as_source_spec().expected_revision());
    }
    for asset in lock.assets.values_mut() {
        if let Some(rev) = rev_by_source.get(&asset.source) {
            // A moved ref clears the content hash: these kinds are not refetched here,
            // and the empty hash is what makes the next sync fetch the new ref instead
            // of trusting a pin whose content it never saw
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

/// Record inline MCP entries exactly as a sync would.
fn pin_inline_mcps(lock: &mut LockFile, cfg: &Config, scope: Scope, cfg_dir: &Path) -> Result<()> {
    // A sync with no MCP-capable agent prunes every MCP asset, so pinning one would only drift
    if resolve_mcp_settings_targets(cfg, scope, cfg_dir)?.is_empty() {
        return Ok(());
    }
    for spec in &cfg.mcps {
        if let McpSpec::Inline(inline) = spec {
            let (id, entry) = inline_mcp_lock_asset(inline)?;
            lock.save_tracked_asset(&id, entry);
        }
    }
    Ok(())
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
    prev_assets: &BTreeMap<String, crate::lock::AssetEntry>,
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
        if let Some(now) = next.assets.get(id)
            && (now.hash != prev.hash || now.source_revision != prev.source_revision)
        {
            out.push(Drift {
                status: DriftStatus::Updated,
                id: id.clone(),
            });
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

    /// An agent source retargeted to a new ref gets its pin refreshed like a
    /// command source, so `sync` sees the lock and config agree.
    #[test]
    fn refresh_repins_agent_assets_to_the_configured_ref() {
        let cfg: Config = serde_yaml::from_str(
            "agents:\n  - source: https://example.com/agents\n    ref: v2\n    agents: \"*\"\n",
        )
        .expect("config parses");
        let mut lock = LockFile::default();
        lock.save_tracked_asset(
            "agent::https://example.com/agents::reviewer",
            crate::lock::AssetEntry {
                kind: "agent".into(),
                name: "reviewer".into(),
                hash: "h".into(),
                source: "https://example.com/agents".into(),
                destination: ".claude/agents/reviewer.md".into(),
                source_revision: "ref:v1".into(),
                has_secrets: false,
            },
        );
        refresh_asset_revisions(&mut lock, &cfg);
        let entry = &lock.assets["agent::https://example.com/agents::reviewer"];
        assert_eq!(entry.source_revision, "ref:v2");
        // The content was never fetched at v2, so the next sync must refetch it
        assert!(entry.hash.is_empty());

        lock.assets
            .get_mut("agent::https://example.com/agents::reviewer")
            .unwrap()
            .hash = "h2".into();
        refresh_asset_revisions(&mut lock, &cfg);
        assert_eq!(
            lock.assets["agent::https://example.com/agents::reviewer"].hash,
            "h2"
        );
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
                crate::lock::AssetEntry {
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
        refresh_asset_revisions(&mut lock, &cfg);
        for a in lock.assets.values() {
            assert_eq!(a.source_revision, "ref:v2");
            // A marketplace hash proves ownership of what the tool's file declares,
            // so it survives the repin; only content hashes are cleared
            assert_eq!(a.hash.is_empty(), a.kind == "plugin", "{}", a.kind);
        }
        assert_eq!(configured_source_count(&cfg), 1);
    }

    #[test]
    fn source_count_is_zero_for_empty_config() {
        let cfg: Config = serde_yaml::from_str("{}").expect("config parses");
        assert_eq!(configured_source_count(&cfg), 0);
    }
}
