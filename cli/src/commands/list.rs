//! Module that contains `kasetto list`, which prints the installed skills, MCPs,
//! commands, instructions, subagents, and plugins read from the lock.

use serde::Serialize;

use crate::cli::ListKind;
use crate::colors::{RESET, SECONDARY};
use crate::error::Result;
use crate::fsops::{resolve_dest, scope_root};
use crate::lock::{LockFile, load_lock};
use crate::model::{InstalledSkill, Scope, resolve_scope};
use crate::profile::{format_updated_ago, read_skill_profile};
use crate::state::{RuntimeState, load_runtime_state};
use crate::ui::{
    color_stdout_enabled, print_json, print_section_header, print_source_header, print_tip,
    print_tree_leaf, short_source,
};

#[derive(Clone, Serialize)]
pub(crate) struct AssetEntry {
    pub name: String,
    pub scope: Scope,
    pub pack_file: String,
    pub source: String,
}

pub(crate) fn run(
    as_json: bool,
    kind: ListKind,
    plain: bool,
    quiet: bool,
    scope_override: Option<Scope>,
) -> Result<()> {
    if quiet && !as_json {
        return Ok(());
    }

    let color = !plain && color_stdout_enabled();

    let project_root = std::env::current_dir().unwrap_or_default();
    let merged = scope_override.is_none();
    let (mut skills, mut mcps, mut commands, mut instructions, mut agents, mut plugins) =
        load_installed_assets(scope_override, &project_root)?;

    if !matches!(kind, ListKind::All | ListKind::Skills) {
        skills.clear();
    }
    if !matches!(kind, ListKind::All | ListKind::Mcps) {
        mcps.clear();
    }
    if !matches!(kind, ListKind::All | ListKind::Commands) {
        commands.clear();
    }
    if !matches!(kind, ListKind::All | ListKind::Instructions) {
        instructions.clear();
    }
    if !matches!(kind, ListKind::All | ListKind::Agents) {
        agents.clear();
    }
    if !matches!(kind, ListKind::All | ListKind::Plugins) {
        plugins.clear();
    }

    if as_json {
        let output = serde_json::json!({
            "skills": skills,
            "mcps": mcps,
            "commands": commands,
            "instructions": instructions,
            "agents": agents,
            "plugins": plugins,
            "merged_scopes": merged,
        });
        return print_json(&output);
    }

    let has_anything = !skills.is_empty()
        || !mcps.is_empty()
        || !commands.is_empty()
        || !instructions.is_empty()
        || !agents.is_empty()
        || !plugins.is_empty();
    if !has_anything {
        print_nothing_installed(kind, !color);
        return Ok(());
    }

    let plain = !color;
    // Sections are separated by a blank line, but the first one starts the
    // output, so it must not open on one
    let mut printed = false;
    print_skills_tree(&skills, plain, &mut printed);
    print_assets_tree("MCP Servers", &mcps, "installed", plain, &mut printed);
    print_assets_tree("Commands", &commands, "installed", plain, &mut printed);
    print_assets_tree(
        "Instructions",
        &instructions,
        "installed",
        plain,
        &mut printed,
    );
    print_assets_tree("Agents", &agents, "installed", plain, &mut printed);
    print_assets_tree("Plugins", &plugins, "enabled", plain, &mut printed);

    Ok(())
}

/// Empty-state line. A `--type` filter that matched nothing is a different
/// situation from an empty install, and only the latter warrants the
/// scaffold-a-config tip.
fn print_nothing_installed(kind: ListKind, plain: bool) {
    let line = match kind {
        ListKind::All => "Nothing installed",
        ListKind::Skills => "No skills installed",
        ListKind::Mcps => "No MCP servers installed",
        ListKind::Commands => "No commands installed",
        ListKind::Instructions => "No instructions installed",
        ListKind::Agents => "No agents installed",
        ListKind::Plugins => "No plugins enabled",
    };
    if plain {
        println!("{line}");
    } else {
        println!("{SECONDARY}{line}{RESET}");
    }
    if matches!(kind, ListKind::All) {
        print_tip(
            "run `kst init` to scaffold a config, then `kst sync` to install your assets",
            plain,
        );
    }
}

fn print_skills_tree(skills: &[InstalledSkill], plain: bool, printed: &mut bool) {
    if skills.is_empty() {
        return;
    }
    print_section_header("Skills", Some((skills.len(), "installed")), *printed, plain);
    *printed = true;

    // Group by source, preserve first-seen order, keep skills inside sorted
    let mut groups: Vec<(String, Vec<&InstalledSkill>)> = Vec::new();
    for s in skills {
        if let Some(g) = groups.iter_mut().find(|(k, _)| k == &s.source) {
            g.1.push(s);
        } else {
            groups.push((s.source.clone(), vec![s]));
        }
    }
    for (source, items) in &mut groups {
        // Rows show the skill id, so order them by it rather than by display name
        items.sort_by_cached_key(|s| s.skill.to_lowercase());
        let repo = short_source(source);
        print_source_header(&repo, Some(items.len()), Some(false), plain);
        for (i, s) in items.iter().enumerate() {
            let is_last = i == items.len() - 1;
            print_tree_leaf(is_last, &s.skill, plain);
        }
    }
}

fn print_assets_tree(
    label: &str,
    rows: &[AssetEntry],
    status: &str,
    plain: bool,
    printed: &mut bool,
) {
    if rows.is_empty() {
        return;
    }
    print_section_header(label, Some((rows.len(), status)), *printed, plain);
    *printed = true;

    let mut groups: Vec<(String, Vec<&AssetEntry>)> = Vec::new();
    for a in rows {
        if let Some(g) = groups.iter_mut().find(|(k, _)| k == &a.source) {
            g.1.push(a);
        } else {
            groups.push((a.source.clone(), vec![a]));
        }
    }
    for (source, items) in &groups {
        let repo = short_source(source);
        print_source_header(&repo, Some(items.len()), Some(false), plain);
        for (i, a) in items.iter().enumerate() {
            let is_last = i == items.len() - 1;
            print_tree_leaf(is_last, &a.name, plain);
        }
    }
}

type InstalledAssets = (
    Vec<InstalledSkill>,
    Vec<AssetEntry>,
    Vec<AssetEntry>,
    Vec<AssetEntry>,
    Vec<AssetEntry>,
    Vec<AssetEntry>,
);

fn load_installed_assets(
    scope_override: Option<Scope>,
    project_root: &std::path::Path,
) -> Result<InstalledAssets> {
    if let Some(s) = scope_override {
        let scope = resolve_scope(Some(s), None)?;
        let lock = load_lock(scope, project_root)?;
        let runtime = load_runtime_state(scope, project_root)?;
        return Ok((
            installed_skills_from_lock(&lock, &runtime, scope, project_root, false),
            mcp_asset_entries(&lock, scope),
            kind_asset_entries(&lock, scope, "command"),
            kind_asset_entries(&lock, scope, "instructions"),
            kind_asset_entries(&lock, scope, "agent"),
            kind_asset_entries(&lock, scope, "plugin"),
        ));
    }
    let global_lock = load_lock(Scope::Global, project_root)?;
    let project_lock = load_lock(Scope::Project, project_root)?;
    let global_runtime = load_runtime_state(Scope::Global, project_root)?;
    let project_runtime = load_runtime_state(Scope::Project, project_root)?;
    let mut skills = installed_skills_from_lock(
        &global_lock,
        &global_runtime,
        Scope::Global,
        project_root,
        true,
    );
    skills.extend(installed_skills_from_lock(
        &project_lock,
        &project_runtime,
        Scope::Project,
        project_root,
        true,
    ));
    skills.sort_by_cached_key(|s| (scope_ord(s.scope), s.name.to_lowercase()));
    let mut mcps = mcp_asset_entries(&global_lock, Scope::Global);
    mcps.extend(mcp_asset_entries(&project_lock, Scope::Project));
    mcps.sort_by_cached_key(|m| (m.name.to_lowercase(), scope_ord(m.scope)));
    let mut commands = kind_asset_entries(&global_lock, Scope::Global, "command");
    commands.extend(kind_asset_entries(&project_lock, Scope::Project, "command"));
    commands.sort_by_cached_key(|m| (m.name.to_lowercase(), scope_ord(m.scope)));
    let mut instructions = kind_asset_entries(&global_lock, Scope::Global, "instructions");
    instructions.extend(kind_asset_entries(
        &project_lock,
        Scope::Project,
        "instructions",
    ));
    instructions.sort_by_cached_key(|m| (m.name.to_lowercase(), scope_ord(m.scope)));
    let mut agents = kind_asset_entries(&global_lock, Scope::Global, "agent");
    agents.extend(kind_asset_entries(&project_lock, Scope::Project, "agent"));
    agents.sort_by_cached_key(|m| (m.name.to_lowercase(), scope_ord(m.scope)));
    let mut plugins = kind_asset_entries(&global_lock, Scope::Global, "plugin");
    plugins.extend(kind_asset_entries(&project_lock, Scope::Project, "plugin"));
    plugins.sort_by_cached_key(|m| (m.name.to_lowercase(), scope_ord(m.scope)));
    Ok((skills, mcps, commands, instructions, agents, plugins))
}

fn kind_asset_entries(lock: &LockFile, scope: Scope, kind: &str) -> Vec<AssetEntry> {
    let mut out: Vec<AssetEntry> = lock
        .assets
        .iter()
        .filter(|(_, a)| a.kind == kind)
        .map(|(_, a)| AssetEntry {
            name: a.name.clone(),
            scope,
            pack_file: String::new(),
            source: a.source.clone(),
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn mcp_asset_entries(lock: &LockFile, scope: Scope) -> Vec<AssetEntry> {
    let mut out = Vec::new();
    for name in lock.list_installed_mcps() {
        let (pack_file, source) = lock
            .assets
            .iter()
            .filter(|(_, a)| a.kind == "mcp")
            .find(|(_, a)| a.destination.split(',').any(|s| !s.is_empty() && s == name))
            .map(|(_, a)| (a.name.clone(), a.source.clone()))
            .unwrap_or_default();
        out.push(AssetEntry {
            name,
            scope,
            pack_file,
            source,
        });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn scope_ord(s: Scope) -> u8 {
    match s {
        Scope::Global => 0,
        Scope::Project => 1,
    }
}

fn scope_label(s: Scope) -> &'static str {
    match s {
        Scope::Global => "global",
        Scope::Project => "project",
    }
}

fn skill_display_id(lock_scope: Scope, raw_id: &str, composite: bool) -> String {
    if composite {
        format!("{}::{}", scope_label(lock_scope), raw_id)
    } else {
        raw_id.to_string()
    }
}

fn installed_skills_from_lock(
    lock: &LockFile,
    runtime: &RuntimeState,
    lock_scope: Scope,
    project_root: &std::path::Path,
    composite_ids: bool,
) -> Vec<InstalledSkill> {
    let state = lock.state();
    let root = scope_root(lock_scope, project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let mut skills = Vec::new();
    for (id, entry) in &state.skills {
        // `destination` may list several agent dirs (one per configured agent);
        // the first is enough to read the skill profile for display
        let first_dest = entry
            .destination
            .split(',')
            .find(|s| !s.is_empty())
            .unwrap_or(&entry.destination);
        let abs_dest = resolve_dest(first_dest, &root);
        let abs_dest_str = abs_dest.to_string_lossy().to_string();
        let (name, fallback_description) = read_skill_profile(&abs_dest_str, &entry.skill);
        let description = if entry.description.trim().is_empty() {
            fallback_description
        } else {
            entry.description.clone()
        };
        let updated_at = runtime.updated_at(id);
        let updated_ago = format_updated_ago(&updated_at);
        let effective_scope = entry.scope.unwrap_or(lock_scope);
        skills.push(InstalledSkill {
            id: skill_display_id(lock_scope, id, composite_ids),
            scope: effective_scope,
            name,
            description,
            source: entry.source.clone(),
            skill: entry.skill.clone(),
            destination: abs_dest_str,
            hash: entry.hash.clone(),
            source_revision: entry.source_revision.clone(),
            updated_at,
            updated_ago,
        });
    }
    skills.sort_by_cached_key(|s| s.name.to_lowercase());
    skills
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::AssetEntry as LockAsset;

    fn lock_with(kind: &str, name: &str, source: &str) -> LockFile {
        let mut lock = LockFile::default();
        lock.save_tracked_asset(
            &format!("{kind}::{source}::{name}"),
            LockAsset {
                kind: kind.to_string(),
                name: name.to_string(),
                source: source.to_string(),
                ..Default::default()
            },
        );
        lock
    }

    #[test]
    fn kind_asset_entries_selects_agents_only() {
        let mut lock = lock_with("agent", "reviewer", "https://github.com/o/r");
        lock.save_tracked_asset(
            "command::https://github.com/o/r::commit",
            LockAsset {
                kind: "command".into(),
                name: "commit".into(),
                ..Default::default()
            },
        );
        let rows = kind_asset_entries(&lock, Scope::Project, "agent");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "reviewer");
        assert_eq!(rows[0].source, "https://github.com/o/r");
        assert!(matches!(rows[0].scope, Scope::Project));
    }

    #[test]
    fn kind_asset_entries_sorts_agents_by_name() {
        let mut lock = lock_with("agent", "zeta", "s");
        lock.save_tracked_asset(
            "agent::s::Alpha",
            LockAsset {
                kind: "agent".into(),
                name: "Alpha".into(),
                source: "s".into(),
                ..Default::default()
            },
        );
        let names: Vec<_> = kind_asset_entries(&lock, Scope::Global, "agent")
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, ["Alpha", "zeta"]);
    }

    #[test]
    fn agent_entries_serialize_under_agents_key() {
        let lock = lock_with("agent", "reviewer", "s");
        let agents = kind_asset_entries(&lock, Scope::Global, "agent");
        let v = serde_json::json!({ "agents": agents });
        assert_eq!(v["agents"][0]["name"], "reviewer");
        assert_eq!(v["agents"][0]["scope"], "global");
    }

    #[test]
    fn kind_asset_entries_selects_plugins_not_marketplaces() {
        let mut lock = lock_with("plugin", "review@acme", "https://github.com/o/r");
        lock.save_tracked_asset(
            "plugin-marketplace::https://github.com/o/r",
            LockAsset {
                kind: "plugin-marketplace".into(),
                name: "acme".into(),
                source: "https://github.com/o/r".into(),
                ..Default::default()
            },
        );
        let rows = kind_asset_entries(&lock, Scope::Project, "plugin");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "review@acme");
        assert_eq!(rows[0].source, "https://github.com/o/r");
    }

    #[test]
    fn plugin_entries_serialize_under_plugins_key() {
        let lock = lock_with("plugin", "review@acme", "s");
        let plugins = kind_asset_entries(&lock, Scope::Global, "plugin");
        let v = serde_json::json!({ "plugins": plugins });
        assert_eq!(v["plugins"][0]["name"], "review@acme");
        assert_eq!(v["plugins"][0]["scope"], "global");
    }
}
