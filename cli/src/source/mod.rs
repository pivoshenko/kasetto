//! Package that contains skill pack sources: local paths, remote archives, discovery.

mod auth;
mod hosts;
mod parse;
mod remote;

pub(crate) use auth::{auth_env_inline_help, auth_for_request_url, http_fetch_auth_hint};
pub(crate) use parse::{BrowseDerived, RepoUrl, derive_browse_url, parse_repo_url};
pub(crate) use remote::rewrite_browse_to_raw_url;

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::{Result, err};
use crate::fsops::{resolve_path, source_cache_lookup, source_cache_store};
use crate::model::{GitPin, SourceSpec};

use auth::UrlRequestAuth;

/// Materialize an immutable-ref archive, preferring the on-disk source cache.
///
/// - Cache hit → return the cached tree; no cleanup (the cache owns it).
/// - Miss with caching on → populate the cache, return its tree; no cleanup.
/// - Caching off → extract into the throwaway `stage`; caller cleans it up.
fn fetch_ref_cached(
    url: &str,
    auth: &UrlRequestAuth,
    user_source: &str,
    stage: &Path,
    sub_dir: Option<&str>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    // Sparse extraction stores only the requested sub-tree, so the cache key must
    // fold in the sub-dir, otherwise two sub-dirs of the same immutable ref would
    // collide on one entry that holds only the first one's files
    let cache_key = match sub_dir {
        Some(s) => format!("{url}\n{s}"),
        None => url.to_string(),
    };
    if let Some(tree) = source_cache_lookup(&cache_key) {
        return Ok((tree, None));
    }
    match source_cache_store(&cache_key, |tree_dir| {
        remote::download_extract(url, auth, tree_dir, user_source, sub_dir)
    }) {
        Some(result) => Ok((result?, None)),
        None => {
            remote::download_extract(url, auth, stage, user_source, sub_dir)?;
            Ok((stage.to_path_buf(), Some(stage.to_path_buf())))
        }
    }
}

fn repo_name_hint(parsed: &RepoUrl) -> String {
    match parsed {
        RepoUrl::GitHub { repo, .. } => repo.clone(),
        RepoUrl::GitLab { project_path, .. } => project_path
            .split('/')
            .next_back()
            .unwrap_or(project_path)
            .to_string(),
        RepoUrl::Bitbucket { repo_slug, .. } => repo_slug.clone(),
        RepoUrl::Gitea { repo, .. } => repo.clone(),
    }
}

fn resolve_source_root(base_root: &Path, sub_dir: Option<&str>) -> Result<PathBuf> {
    let Some(sub_dir) = sub_dir else {
        return Ok(base_root.to_path_buf());
    };

    let trimmed = sub_dir.trim();
    if trimmed.is_empty() {
        return Err(err("source `sub-dir` cannot be empty"));
    }

    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return Err(err("source `sub-dir` must be relative"));
    }
    if rel
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
    {
        return Err(err("source `sub-dir` must not escape the source root"));
    }

    // Name the sub-dir as written in the config, not `resolved`: the latter is
    // an absolute path inside the extraction stage dir, which is deleted when
    // the run ends, so it is unactionable in the error the user actually reads
    let resolved = base_root.join(rel);
    if !resolved.exists() {
        return Err(err(format!("source sub-dir not found: {trimmed}")));
    }
    if !resolved.is_dir() {
        return Err(err(format!("source sub-dir is not a directory: {trimmed}")));
    }
    Ok(resolved)
}

/// `true` when a `source:` value is a local filesystem path rather than a
/// URL-style remote — the same discriminator [`materialize_source`] branches
/// on, shared so `sync --update-local` classifies sources identically.
pub(crate) fn is_local_source(source: &str) -> bool {
    !source.contains("://")
}

pub(crate) fn materialize_source(
    src: &SourceSpec,
    cfg_dir: &Path,
    stage: &Path,
) -> Result<MaterializedSource> {
    if !is_local_source(&src.source) {
        let parsed = parse_repo_url(&src.source)?;
        let pin = src.git_pin();

        // Only the requested sub-dir needs extracting; pass it down so a monorepo
        // tarball is filtered to that sub-tree instead of written out in full
        let sub = src.sub_dir.as_deref();

        // `root` is the materialized repository root (the cached tree on a hit,
        // else the freshly-extracted `stage`); `cleanup_dir` is `Some` only when
        // `root` is a throwaway stage the caller should delete afterwards
        let (root, source_revision, cleanup_dir) = match &pin {
            GitPin::Ref(r) => {
                // Immutable ref: URL fully determines content, so it is cacheable
                let (url, auth) = remote::remote_repo_archive_ref(&parsed, r);
                let (root, cleanup) = fetch_ref_cached(&url, &auth, &src.source, stage, sub)?;
                (root, format!("ref:{r}"), cleanup)
            }
            GitPin::Branch(b) => {
                let (url, auth) = remote::remote_repo_archive_branch(&parsed, b);
                remote::download_extract(&url, &auth, stage, &src.source, sub)?;
                (
                    stage.to_path_buf(),
                    format!("branch:{b}"),
                    Some(stage.to_path_buf()),
                )
            }
            GitPin::Default => {
                let (url, auth) = remote::remote_repo_archive_branch(&parsed, "main");
                remote::download_extract(&url, &auth, stage, &src.source, sub).or_else(|_| {
                    let (url, auth) = remote::remote_repo_archive_branch(&parsed, "master");
                    remote::download_extract(&url, &auth, stage, &src.source, sub).map_err(|e2| {
                        err(format!("{e2} (also tried branch `master` after `main`)"))
                    })
                })?;
                (
                    stage.to_path_buf(),
                    "branch:main".into(),
                    Some(stage.to_path_buf()),
                )
            }
        };

        let source_root = resolve_source_root(&root, src.sub_dir.as_deref())?;
        let hint = src
            .sub_dir
            .as_deref()
            .and_then(|sub_dir| Path::new(sub_dir).file_name())
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(|name| name.to_string())
            .unwrap_or_else(|| repo_name_hint(&parsed));
        let available = discover_with_root_name(&source_root, Some(hint.as_str()))?;
        Ok(MaterializedSource {
            source_revision,
            available,
            source_root,
            cleanup_dir,
        })
    } else {
        let root = resolve_path(cfg_dir, &src.source);
        // `discover` finds nothing in a missing folder, and an empty selection
        // would prune everything this source installed earlier
        if !root.exists() {
            return Err(err(format!("local source not found: {}", root.display())));
        }
        if !root.is_dir() {
            return Err(err(format!(
                "local source is not a directory: {}",
                root.display()
            )));
        }
        let source_root = resolve_source_root(&root, src.sub_dir.as_deref())?;
        let available = discover(&source_root)?;
        Ok(MaterializedSource {
            source_revision: "local".into(),
            available,
            source_root,
            cleanup_dir: None,
        })
    }
}

pub(crate) struct MaterializedSource {
    pub source_revision: String,
    pub available: HashMap<String, PathBuf>,
    pub source_root: PathBuf,
    pub cleanup_dir: Option<PathBuf>,
}

pub(crate) fn discover(root: &Path) -> Result<HashMap<String, PathBuf>> {
    let root_name = root.file_name().and_then(|name| name.to_str());
    discover_with_root_name(root, root_name)
}

fn discover_with_root_name(
    root: &Path,
    root_name: Option<&str>,
) -> Result<HashMap<String, PathBuf>> {
    let mut out = HashMap::new();
    let root_skill_name = if root.join("SKILL.md").is_file() {
        if let Some(name) = root_name.filter(|name| !name.is_empty()) {
            out.insert(name.to_string(), root.to_path_buf());
            Some(name.to_string())
        } else {
            None
        }
    } else {
        None
    };
    discover_skills_in_subdir(root, &mut out)?;
    discover_skills_in_subdir(&root.join("skills"), &mut out)?;
    if let Some(ref name) = root_skill_name
        && out.get(name).is_some_and(|p| p != root)
    {
        eprintln!("warning: subdirectory skill `{name}` shadows root-level SKILL.md");
    }
    Ok(out)
}

fn discover_skills_in_subdir(base: &Path, out: &mut HashMap<String, PathBuf>) -> Result<()> {
    if !base.exists() {
        return Ok(());
    }
    for e in fs::read_dir(base)? {
        let e = e?;
        if !e.path().is_dir() {
            continue;
        }
        let d = e.path();
        if d.join("SKILL.md").is_file() {
            out.insert(e.file_name().to_string_lossy().into_owned(), d);
        }
    }
    Ok(())
}

pub(crate) fn discover_mcps(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();

    // .mcp.json is the Claude Code convention
    for name in [".mcp.json", "mcp.json"] {
        let p = root.join(name);
        if p.is_file() {
            out.push(p);
        }
    }

    if root.join("mcp").exists() && !root.join("mcps").exists() {
        eprintln!(
            "warning: found a `mcp/` directory but Kasetto now scans `mcps/`; \
             rename it to suppress this warning"
        );
    }

    let mcp_dir = root.join("mcps");
    if mcp_dir.exists() {
        for e in fs::read_dir(mcp_dir)? {
            let e = e?;
            let path = e.path();
            if e.file_type()?.is_file() && path.extension().is_some_and(|ext| ext == "json") {
                out.push(path);
            }
        }
    }

    Ok(out)
}

/// Resolve one `McpEntry` to a file path, mirroring skill discovery convention.
///
/// - `Name("github")` → `<root>/mcps/github.json`
/// - `Obj { name: "github", path: Some("tools") }` → `<root>/tools/github.json`
/// - `Obj { name: "github", path: None }` → `<root>/mcps/github.json`
///
/// `.json` is appended automatically when the name has no extension.
pub(crate) fn resolve_mcp_entry(root: &Path, entry: &crate::model::McpEntry) -> Result<PathBuf> {
    let (name, dir) = match entry {
        crate::model::McpEntry::Name(n) => (n.as_str(), "mcps"),
        crate::model::McpEntry::Obj { name, path } => {
            (name.as_str(), path.as_deref().unwrap_or("mcps"))
        }
    };
    let filename = if name.ends_with(".json") {
        name.to_string()
    } else {
        format!("{name}.json")
    };
    let target = root.join(dir).join(&filename);
    if target.is_file() {
        Ok(target)
    } else {
        Err(err(format!(
            "MCP entry not found: {filename} in {dir}/ (resolved to {})",
            target.display()
        )))
    }
}

/// Walk `<root>/commands/**/*.md` and return a map of namespaced name → file path.
///
/// Subdirectory nesting becomes `:` separated namespaces:
/// - `commands/commit.md` → `commit`
/// - `commands/git/commit.md` → `git:commit`
/// - `commands/git/work/status.md` → `git:work:status`
pub(crate) fn discover_commands(root: &Path) -> Result<HashMap<String, PathBuf>> {
    let mut out = HashMap::new();
    let base = root.join("commands");
    if !base.exists() {
        return Ok(out);
    }
    walk_md(&base, &base, &["md"], &mut out)?;
    Ok(out)
}

/// Recursively walk `cur`, collecting files whose extension is in `exts` into a
/// map of `:`-namespaced name (relative path with separators → `:`, stem only)
/// → path. Shared by command (`md`) and instruction (`md`/`mdc`) discovery.
fn walk_md(
    base: &Path,
    cur: &Path,
    exts: &[&str],
    out: &mut HashMap<String, PathBuf>,
) -> Result<()> {
    for e in fs::read_dir(cur)? {
        let e = e?;
        let path = e.path();
        let ft = e.file_type()?;
        if ft.is_dir() {
            walk_md(base, &path, exts, out)?;
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str());
        if !ext.is_some_and(|ext| exts.contains(&ext)) {
            continue;
        }
        let rel = match path.strip_prefix(base) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let mut parts: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => s.to_str().map(str::to_string),
                _ => None,
            })
            .collect();
        let Some(last) = parts.last_mut() else {
            continue;
        };
        if let Some(stem) = Path::new(last.as_str())
            .file_stem()
            .and_then(|s| s.to_str())
        {
            *last = stem.to_string();
        }
        let name = parts.join(":");
        out.insert(name, path);
    }
    Ok(())
}

/// Resolve one `CommandEntry` to a file path.
///
/// - `Name("review-pr")` → look up by namespaced name in `discover_commands`.
/// - `Obj { name: "deploy", path: Some("ops") }` → `<root>/ops/deploy.md`.
/// - `Obj { name: "deploy", path: None }` → look up by namespaced name.
pub(crate) fn resolve_command_entry(
    root: &Path,
    entry: &crate::model::CommandEntry,
) -> Result<(String, PathBuf)> {
    match entry {
        crate::model::CommandEntry::Name(n) => resolve_named_command(root, n),
        crate::model::CommandEntry::Obj { name, path } => {
            if let Some(dir) = path {
                let filename = if name.ends_with(".md") {
                    name.clone()
                } else {
                    format!("{name}.md")
                };
                let target = root.join(dir).join(&filename);
                if target.is_file() {
                    let derived = name.trim_end_matches(".md").to_string();
                    Ok((derived, target))
                } else {
                    Err(err(format!(
                        "command entry not found: {filename} in {dir}/ (resolved to {})",
                        target.display()
                    )))
                }
            } else {
                resolve_named_command(root, name)
            }
        }
    }
}

fn resolve_named_command(root: &Path, name: &str) -> Result<(String, PathBuf)> {
    let available = discover_commands(root)?;
    if let Some(path) = available.get(name) {
        return Ok((name.to_string(), path.clone()));
    }
    Err(err(format!(
        "command entry not found: {name} (looked in commands/ with subdir namespaces)"
    )))
}

/// List `<root>/agents/*.md` and return a map of name (file stem) -> file path.
///
/// Flat on purpose: Gemini CLI, Goose, OpenHands and Cline read only the top level
/// of their agents directory, so a nested source agent would have no portable name.
/// `README.md` is skipped, as OpenHands does, so a repository can document its agents.
pub(crate) fn discover_agents(root: &Path) -> Result<HashMap<String, PathBuf>> {
    let mut out = HashMap::new();
    let base = root.join("agents");
    if !base.is_dir() {
        return Ok(out);
    }
    for e in fs::read_dir(&base)? {
        let e = e?;
        let path = e.path();
        if !e.file_type()?.is_file() || path.extension().and_then(|s| s.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.eq_ignore_ascii_case("readme") {
            continue;
        }
        out.insert(stem.to_string(), path);
    }
    Ok(out)
}

/// Resolve one `AgentEntry` to a file path.
///
/// - `Name("reviewer")` -> `<root>/agents/reviewer.md`.
/// - `Obj { name: "reviewer", path: Some("team") }` -> `<root>/team/reviewer.md`.
pub(crate) fn resolve_agent_entry(
    root: &Path,
    entry: &crate::model::AgentEntry,
) -> Result<(String, PathBuf)> {
    let (name, dir) = match entry {
        crate::model::AgentEntry::Name(n) => (n.as_str(), "agents"),
        crate::model::AgentEntry::Obj { name, path } => {
            (name.as_str(), path.as_deref().unwrap_or("agents"))
        }
    };
    let name = name.trim_end_matches(".md");
    let target = root.join(dir).join(format!("{name}.md"));
    if target.is_file() {
        Ok((name.to_string(), target))
    } else {
        Err(err(format!(
            "agent entry not found: {name}.md in {dir}/ (resolved to {})",
            target.display()
        )))
    }
}

/// Walk `<root>/instructions/**/*.{md,mdc}` and return a map of namespaced name → file path.
///
/// Mirrors [`discover_commands`]: subdirectory nesting becomes `:`-separated
/// namespaces. Both `.md` and `.mdc` (Cursor) sources are picked up.
pub(crate) fn discover_instructions(root: &Path) -> Result<HashMap<String, PathBuf>> {
    let mut out = HashMap::new();
    let base = root.join("instructions");
    if !base.exists() {
        return Ok(out);
    }
    walk_md(&base, &base, &["md", "mdc"], &mut out)?;
    Ok(out)
}

/// Resolve one `InstructionEntry` to a file path.
///
/// - `Name("style")` → look up by namespaced name in `discover_instructions`.
/// - `Obj { name: "style", path: Some("house") }` → `<root>/house/style.{md,mdc}`.
/// - `Obj { name: "style", path: None }` → look up by namespaced name.
pub(crate) fn resolve_instruction_entry(
    root: &Path,
    entry: &crate::model::InstructionEntry,
) -> Result<(String, PathBuf)> {
    match entry {
        crate::model::InstructionEntry::Name(n) => resolve_named_instruction(root, n),
        crate::model::InstructionEntry::Obj { name, path } => {
            let Some(dir) = path else {
                return resolve_named_instruction(root, name);
            };
            let base = root.join(dir);
            // Accept an explicit extension, else try .md then .mdc
            let candidates: Vec<PathBuf> = if name.ends_with(".md") || name.ends_with(".mdc") {
                vec![base.join(name)]
            } else {
                vec![
                    base.join(format!("{name}.md")),
                    base.join(format!("{name}.mdc")),
                ]
            };
            for target in &candidates {
                if target.is_file() {
                    let derived = name
                        .trim_end_matches(".mdc")
                        .trim_end_matches(".md")
                        .to_string();
                    return Ok((derived, target.clone()));
                }
            }
            Err(err(format!(
                "instruction entry not found: {name} in {dir}/ (looked for .md/.mdc)"
            )))
        }
    }
}

fn resolve_named_instruction(root: &Path, name: &str) -> Result<(String, PathBuf)> {
    let available = discover_instructions(root)?;
    if let Some(path) = available.get(name) {
        return Ok((name.to_string(), path.clone()));
    }
    Err(err(format!(
        "instruction entry not found: {name} (looked in instructions/ with subdir namespaces)"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::{SkillsField, SourceSpec};

    #[test]
    fn is_local_source_discriminates_paths_from_urls() {
        assert!(is_local_source("./skills"));
        assert!(is_local_source("../pack"));
        assert!(is_local_source("/abs/path"));
        assert!(is_local_source("skills/local"));
        assert!(!is_local_source("https://github.com/org/repo"));
        assert!(!is_local_source("http://example.com/pack"));
    }

    #[test]
    fn local_materialize_does_not_set_cleanup_dir() {
        let root = temp_dir("kasetto-local-src");
        let skill_dir = root.join("demo-skill");
        fs::create_dir_all(&skill_dir).expect("create dirs");
        fs::write(skill_dir.join("SKILL.md"), "# Demo\n\nDesc\n").expect("write skill");

        let src = SourceSpec {
            source: root.to_string_lossy().to_string(),
            branch: None,
            git_ref: None,
            sub_dir: None,
            skills: SkillsField::Wildcard("*".to_string()),
        };
        let stage = temp_dir("kasetto-stage");
        let materialized =
            materialize_source(&src, Path::new("/"), &stage).expect("materialize local");

        assert!(materialized.cleanup_dir.is_none());
        assert!(materialized.available.contains_key("demo-skill"));
        assert!(root.exists());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&stage);
    }

    #[test]
    fn local_materialize_supports_sub_dir() {
        let root = temp_dir("kasetto-local-subdir-src");
        let nested = root.join("plugins/swift-apple-expert");
        fs::create_dir_all(&nested).expect("create dirs");
        fs::write(nested.join("SKILL.md"), "# Nested\n\nDesc\n").expect("write skill");

        let src = SourceSpec {
            source: root.to_string_lossy().to_string(),
            branch: None,
            git_ref: None,
            sub_dir: Some("plugins/swift-apple-expert".to_string()),
            skills: SkillsField::Wildcard("*".to_string()),
        };

        let stage = temp_dir("kasetto-stage-subdir");
        let materialized =
            materialize_source(&src, Path::new("/"), &stage).expect("materialize local subdir");

        assert!(materialized.available.contains_key("swift-apple-expert"));
        assert_eq!(
            materialized.available.get("swift-apple-expert").unwrap(),
            &nested
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&stage);
    }

    #[test]
    fn discover_supports_root_level_skill_with_hint() {
        let root = temp_dir("kasetto-root-skill");
        fs::create_dir_all(&root).expect("create dirs");
        fs::write(root.join("SKILL.md"), "# Root\n\nDesc\n").expect("write skill");

        let available =
            discover_with_root_name(&root, Some("raycast-script-creator")).expect("discover");
        assert!(available.contains_key("raycast-script-creator"));
        assert_eq!(available.get("raycast-script-creator").unwrap(), &root);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_uses_local_directory_name_for_root_level_skill() {
        let root = temp_dir("kasetto-root-skill-local");
        fs::create_dir_all(&root).expect("create dirs");
        fs::write(root.join("SKILL.md"), "# Root\n\nDesc\n").expect("write skill");

        let available = discover(&root).expect("discover");
        let root_name = root.file_name().unwrap().to_string_lossy().to_string();
        assert!(available.contains_key(&root_name));
        assert_eq!(available.get(&root_name).unwrap(), &root);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_mcps_finds_root_dot_mcp_json() {
        let root = temp_dir("kasetto-mcp-root");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers":{"tool":{"command":"x"}}}"#,
        )
        .unwrap();

        let mcps = discover_mcps(&root).unwrap();
        assert_eq!(mcps.len(), 1);
        assert!(mcps[0].ends_with(".mcp.json"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_mcps_finds_root_mcp_json() {
        let root = temp_dir("kasetto-mcp-root2");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("mcp.json"),
            r#"{"mcpServers":{"tool":{"command":"x"}}}"#,
        )
        .unwrap();

        let mcps = discover_mcps(&root).unwrap();
        assert_eq!(mcps.len(), 1);
        assert!(mcps[0].ends_with("mcp.json"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_mcps_finds_mcps_subdir_and_root() {
        let root = temp_dir("kasetto-mcp-both");
        let mcp_dir = root.join("mcps");
        fs::create_dir_all(&mcp_dir).unwrap();
        fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers":{"a":{"command":"x"}}}"#,
        )
        .unwrap();
        fs::write(
            mcp_dir.join("extra.json"),
            r#"{"mcpServers":{"b":{"command":"y"}}}"#,
        )
        .unwrap();

        let mcps = discover_mcps(&root).unwrap();
        assert_eq!(mcps.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_mcps_returns_empty_when_nothing() {
        let root = temp_dir("kasetto-mcp-empty");
        fs::create_dir_all(&root).unwrap();

        let mcps = discover_mcps(&root).unwrap();
        assert!(mcps.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_mcp_entry_name_looks_in_mcps_dir() {
        let root = temp_dir("kasetto-entry-name");
        let mcps_dir = root.join("mcps");
        fs::create_dir_all(&mcps_dir).unwrap();
        fs::write(
            mcps_dir.join("github.json"),
            r#"{"mcpServers":{"github":{"command":"x"}}}"#,
        )
        .unwrap();

        let entry = crate::model::McpEntry::Name("github".into());
        let path = resolve_mcp_entry(&root, &entry).unwrap();
        assert!(path.ends_with("mcps/github.json"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_mcp_entry_name_auto_appends_json() {
        let root = temp_dir("kasetto-entry-ext");
        let mcps_dir = root.join("mcps");
        fs::create_dir_all(&mcps_dir).unwrap();
        fs::write(
            mcps_dir.join("linear.json"),
            r#"{"mcpServers":{"linear":{"command":"x"}}}"#,
        )
        .unwrap();

        // "linear" (no extension) should find "linear.json"
        let entry = crate::model::McpEntry::Name("linear".into());
        let path = resolve_mcp_entry(&root, &entry).unwrap();
        assert!(path.ends_with("linear.json"));

        // "linear.json" (explicit extension) should also work
        let entry_ext = crate::model::McpEntry::Name("linear.json".into());
        let path_ext = resolve_mcp_entry(&root, &entry_ext).unwrap();
        assert!(path_ext.ends_with("linear.json"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_mcp_entry_obj_uses_custom_path() {
        let root = temp_dir("kasetto-entry-obj");
        let tools_dir = root.join("tools");
        fs::create_dir_all(&tools_dir).unwrap();
        fs::write(
            tools_dir.join("my-server.json"),
            r#"{"mcpServers":{"my-server":{"command":"x"}}}"#,
        )
        .unwrap();

        let entry = crate::model::McpEntry::Obj {
            name: "my-server".into(),
            path: Some("tools".into()),
        };
        let path = resolve_mcp_entry(&root, &entry).unwrap();
        assert!(path.ends_with("tools/my-server.json"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_commands_walks_nested_subdirs() {
        let root = temp_dir("kasetto-cmd-disc");
        let nested = root.join("commands/git/work");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("commands/commit.md"), "---\n---\nbody\n").unwrap();
        fs::write(root.join("commands/git/commit.md"), "x").unwrap();
        fs::write(nested.join("status.md"), "x").unwrap();
        fs::write(root.join("commands/not-md.txt"), "ignored").unwrap();

        let map = discover_commands(&root).unwrap();
        assert_eq!(map.len(), 3);
        assert!(map.contains_key("commit"));
        assert!(map.contains_key("git:commit"));
        assert!(map.contains_key("git:work:status"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_command_entry_name_uses_discovery() {
        let root = temp_dir("kasetto-cmd-resolve");
        fs::create_dir_all(root.join("commands/git")).unwrap();
        fs::write(root.join("commands/git/commit.md"), "x").unwrap();

        let entry = crate::model::CommandEntry::Name("git:commit".to_string());
        let (name, path) = resolve_command_entry(&root, &entry).unwrap();
        assert_eq!(name, "git:commit");
        assert!(path.ends_with("commands/git/commit.md"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_agents_is_flat_and_skips_readme() {
        let root = temp_dir("kasetto-agent-disc");
        fs::create_dir_all(root.join("agents/team")).unwrap();
        fs::write(root.join("agents/reviewer.md"), "x").unwrap();
        fs::write(root.join("agents/README.md"), "x").unwrap();
        fs::write(root.join("agents/notes.txt"), "x").unwrap();
        fs::write(root.join("agents/team/nested.md"), "x").unwrap();

        let map = discover_agents(&root).unwrap();
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("reviewer"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_agent_entry_honors_path_override() {
        let root = temp_dir("kasetto-agent-resolve");
        fs::create_dir_all(root.join("team")).unwrap();
        fs::write(root.join("team/reviewer.md"), "x").unwrap();

        let entry = crate::model::AgentEntry::Obj {
            name: "reviewer".into(),
            path: Some("team".into()),
        };
        let (name, path) = resolve_agent_entry(&root, &entry).unwrap();
        assert_eq!(name, "reviewer");
        assert!(path.ends_with("team/reviewer.md"));
        let missing = crate::model::AgentEntry::Name("reviewer".into());
        assert!(resolve_agent_entry(&root, &missing).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_instructions_walks_nested_and_picks_mdc() {
        let root = temp_dir("kasetto-instruction-disc");
        let nested = root.join("instructions/house");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("instructions/style.md"), "---\n---\nbody\n").unwrap();
        fs::write(nested.join("security.mdc"), "x").unwrap();
        fs::write(root.join("instructions/not-md.txt"), "ignored").unwrap();

        let map = discover_instructions(&root).unwrap();
        assert_eq!(map.len(), 2);
        assert!(map.contains_key("style"));
        assert!(map.contains_key("house:security"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_instruction_entry_obj_with_path_tries_mdc() {
        let root = temp_dir("kasetto-instruction-obj");
        fs::create_dir_all(root.join("house")).unwrap();
        fs::write(root.join("house/style.mdc"), "x").unwrap();

        let entry = crate::model::InstructionEntry::Obj {
            name: "style".to_string(),
            path: Some("house".to_string()),
        };
        let (name, path) = resolve_instruction_entry(&root, &entry).unwrap();
        assert_eq!(name, "style");
        assert!(path.ends_with("house/style.mdc"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_command_entry_obj_with_path() {
        let root = temp_dir("kasetto-cmd-obj");
        fs::create_dir_all(root.join("ops")).unwrap();
        fs::write(root.join("ops/deploy.md"), "x").unwrap();

        let entry = crate::model::CommandEntry::Obj {
            name: "deploy".to_string(),
            path: Some("ops".to_string()),
        };
        let (name, path) = resolve_command_entry(&root, &entry).unwrap();
        assert_eq!(name, "deploy");
        assert!(path.ends_with("ops/deploy.md"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_mcp_entry_obj_defaults_to_mcps_dir() {
        let root = temp_dir("kasetto-entry-obj-default");
        let mcps_dir = root.join("mcps");
        fs::create_dir_all(&mcps_dir).unwrap();
        fs::write(
            mcps_dir.join("server.json"),
            r#"{"mcpServers":{"server":{"command":"x"}}}"#,
        )
        .unwrap();

        let entry = crate::model::McpEntry::Obj {
            name: "server".into(),
            path: None,
        };
        let path = resolve_mcp_entry(&root, &entry).unwrap();
        assert!(path.ends_with("mcps/server.json"));

        let _ = fs::remove_dir_all(&root);
    }
}
