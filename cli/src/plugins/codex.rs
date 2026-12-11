//! Module that contains the Codex side of plugin sync: the one boundary that
//! runs the `codex` CLI, reads of `$CODEX_HOME/config.toml` and the plugin
//! cache, and the mapping from a config source to `codex plugin marketplace add`.
//!
//! Codex installs a plugin only through its own CLI, so Kasetto shells out to it
//! and reads the result back from files. Everything Codex writes lands under
//! `$CODEX_HOME`, which is why Codex is a plugin target in global scope only.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Result, err};
use crate::fsops::{hash_str, resolve_path};
use crate::model::PluginSourceSpec;
use crate::source::{RepoUrl, is_local_source, parse_repo_url};

/// `$CODEX_HOME`, else `~/.codex`.
pub(crate) fn codex_home(home: &Path) -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
}

/// Why a `codex` command did not succeed.
#[derive(Debug)]
pub(crate) enum RunError {
    /// No `codex` executable on PATH.
    Missing,
    /// The command failed; holds a message that ends with its trimmed stderr.
    Failed(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Missing => f.write_str("codex not found on PATH"),
            RunError::Failed(msg) => f.write_str(msg),
        }
    }
}

/// The one boundary that runs the `codex` CLI, so tests can inject a fake.
pub(crate) trait CodexRunner {
    /// Whether a `codex` executable is on PATH, checked without running it.
    fn available(&self) -> bool;
    /// Run `codex <args>` against the Codex that reads `config`, with
    /// `CODEX_HOME` set to its folder, and return its stdout. The home comes from
    /// the target, never the environment, so cleanup acts on the home a lock
    /// entry recorded even after `$CODEX_HOME` changed.
    fn run(&self, config: &Path, args: &[&str]) -> std::result::Result<String, RunError>;
}

/// Runs the `codex` found on PATH.
pub(crate) struct SystemCodex;

impl CodexRunner for SystemCodex {
    fn available(&self) -> bool {
        find_codex().is_some()
    }

    fn run(&self, config: &Path, args: &[&str]) -> std::result::Result<String, RunError> {
        let bin = find_codex().ok_or(RunError::Missing)?;
        let home = config.parent().unwrap_or(config);
        // A neutral working directory keeps a project `.codex/config.toml` layer
        // out of what Codex reads, so only `$CODEX_HOME` applies
        let out = Command::new(&bin)
            .args(args)
            .env("CODEX_HOME", home)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| RunError::Failed(format!("failed to run `codex`: {e}")))?;
        if !out.status.success() {
            return Err(RunError::Failed(format!(
                "`codex {}` failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// The `codex` executable on PATH. An npm install on Windows ships `codex.cmd`,
/// which `Command` does not resolve from a bare name.
fn find_codex() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["codex.exe", "codex.cmd"]
    } else {
        &["codex"]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// The `--json` result of `codex plugin marketplace add`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarketplaceAdded {
    pub marketplace_name: String,
    pub already_added: bool,
}

pub(crate) fn parse_marketplace_added(stdout: &str) -> Result<MarketplaceAdded> {
    serde_json::from_str(stdout.trim()).map_err(|e| {
        err(format!(
            "unexpected `codex plugin marketplace add` output: {e}"
        ))
    })
}

/// How `codex plugin marketplace add` is told about a config source.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CodexSource {
    /// Arguments after `codex plugin marketplace add`, without `--json`.
    pub args: Vec<String>,
    /// The configured tag or branch, which Codex records as the table's `ref`.
    pub git_ref: Option<String>,
    pub git: bool,
}

/// The `marketplace add` arguments for a config source, or `None` for a git
/// source with `sub-dir:`, since Codex reads a marketplace only at the clone root.
pub(crate) fn marketplace_args(
    spec: &PluginSourceSpec,
    cfg_dir: &Path,
) -> Result<Option<CodexSource>> {
    if is_local_source(&spec.source) {
        let mut root = resolve_path(cfg_dir, &spec.source);
        if let Some(sub) = &spec.sub_dir {
            root = root.join(sub);
        }
        // Always absolute: Codex reads a bare `a/b` as the GitHub repository `a/b`
        let root: PathBuf = std::path::absolute(&root)?
            .components()
            .filter(|c| !matches!(c, Component::CurDir))
            .collect();
        return Ok(Some(CodexSource {
            args: vec![root.to_string_lossy().into_owned()],
            git_ref: None,
            git: false,
        }));
    }
    if spec.sub_dir.is_some() {
        return Ok(None);
    }
    let url = match parse_repo_url(&spec.source)? {
        RepoUrl::GitHub {
            host, owner, repo, ..
        } if host == "github.com" => format!("https://github.com/{owner}/{repo}"),
        _ => spec.source.clone(),
    };
    let git_ref = spec.git_ref.clone().or_else(|| spec.branch.clone());
    let mut args = vec![url];
    if let Some(r) = &git_ref {
        args.push("--ref".into());
        args.push(r.clone());
    }
    Ok(Some(CodexSource {
        args,
        git_ref,
        git: true,
    }))
}

/// A `[marketplaces.<name>]` table as Codex wrote it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MarketplaceTable {
    pub source_type: String,
    pub source: String,
    pub git_ref: Option<String>,
}

impl MarketplaceTable {
    /// Lock hash of the fields that say where the marketplace comes from. Codex
    /// rewrites the bookkeeping fields (`last_updated`) on its own.
    pub(crate) fn hash(&self) -> String {
        hash_str(&format!(
            "{}\n{}\n{}",
            self.source_type,
            self.source,
            self.git_ref.as_deref().unwrap_or_default()
        ))
    }
}

/// `config.toml` parsed, or empty when the file does not exist yet.
fn read_config(config: &Path) -> Result<toml::Table> {
    match fs::read_to_string(config) {
        Ok(text) => toml::from_str(&text)
            .map_err(|e| err(format!("invalid TOML in {}: {e}", config.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn marketplace_table(config: &Path, name: &str) -> Result<Option<MarketplaceTable>> {
    let doc = read_config(config)?;
    let Some(table) = doc
        .get("marketplaces")
        .and_then(|m| m.get(name))
        .and_then(toml::Value::as_table)
    else {
        return Ok(None);
    };
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    };
    Ok(Some(MarketplaceTable {
        source_type: field("source_type").unwrap_or_default(),
        source: field("source").unwrap_or_default(),
        git_ref: field("ref"),
    }))
}

/// The manifests Codex looks for in a marketplace root, in the order it reads
/// them; the first that exists wins.
const MANIFESTS: [&str; 4] = [
    ".agents/plugins/marketplace.json",
    ".agents/plugins/api_marketplace.json",
    ".claude-plugin/marketplace.json",
    ".cursor-plugin/marketplace.json",
];

/// Entry names in Codex's own copy of marketplace `name` that Codex cannot load,
/// so `codex plugin add` would not find them. Codex skips a `source` object
/// other than `local`, `url`, `git-subdir` or `npm`, such as Claude's `github`.
///
/// Empty when Codex has no readable copy yet: `codex plugin add` then decides.
pub(crate) fn unloadable_plugins(config: &Path, name: &str) -> Result<HashSet<String>> {
    let Some(table) = marketplace_table(config, name)? else {
        return Ok(HashSet::new());
    };
    let root = match (table.source_type.as_str(), config.parent()) {
        ("git", Some(home)) => home.join(".tmp/marketplaces").join(name),
        ("local", _) => PathBuf::from(&table.source),
        _ => return Ok(HashSet::new()),
    };
    let doc: Option<Value> = MANIFESTS
        .iter()
        .map(|m| root.join(m))
        .find(|p| p.is_file())
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok());
    let entries = doc
        .as_ref()
        .and_then(|d| d.get("plugins"))
        .and_then(Value::as_array);
    Ok(entries
        .into_iter()
        .flatten()
        .filter(|e| match e.get("source") {
            Some(Value::Object(o)) => !matches!(
                o.get("source").and_then(Value::as_str),
                Some("local" | "url" | "git-subdir" | "npm")
            ),
            _ => false,
        })
        .filter_map(|e| e.get("name").and_then(Value::as_str).map(str::to_string))
        .collect())
}

/// A plugin's `[plugins."<plugin>@<marketplace>"]` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginState {
    Absent,
    Enabled,
    Disabled,
}

/// An entry without an `enabled` key counts as enabled, as it does in Codex.
pub(crate) fn plugin_state(config: &Path, id: &str) -> Result<PluginState> {
    let doc = read_config(config)?;
    Ok(match doc.get("plugins").and_then(|p| p.get(id)) {
        None => PluginState::Absent,
        Some(entry) if entry.get("enabled").and_then(toml::Value::as_bool) == Some(false) => {
            PluginState::Disabled
        }
        Some(_) => PluginState::Enabled,
    })
}

/// Whether Codex holds an installed copy: `plugins/cache/<marketplace>/<plugin>/`
/// beside `config.toml` has a version directory.
pub(crate) fn plugin_cached(config: &Path, id: &str) -> bool {
    let (Some((plugin, marketplace)), Some(home)) = (id.rsplit_once('@'), config.parent()) else {
        return false;
    };
    fs::read_dir(home.join("plugins/cache").join(marketplace).join(plugin))
        .is_ok_and(|entries| entries.flatten().any(|e| e.path().is_dir()))
}

/// Uninstall a plugin from the Codex that reads `config`. Codex treats an
/// absent plugin as removed, and also deletes its cache: unlike the settings leg
/// this is an uninstall. A home without a `config.toml` holds nothing to remove,
/// so `codex` is not run against it.
pub(crate) fn remove_plugin(
    runner: &dyn CodexRunner,
    config: &Path,
    id: &str,
) -> std::result::Result<(), RunError> {
    if !config.is_file() {
        return Ok(());
    }
    runner.run(config, &["plugin", "remove", id]).map(|_| ())
}

/// Remove marketplace `name`, but only while its table still hashes to
/// `expected_hash`. Codex errors on an absent marketplace, so the table is
/// read first.
pub(crate) fn remove_marketplace(
    runner: &dyn CodexRunner,
    config: &Path,
    name: &str,
    expected_hash: &str,
) -> std::result::Result<(), RunError> {
    match marketplace_table(config, name) {
        Ok(Some(t)) if t.hash() == expected_hash => runner
            .run(config, &["plugin", "marketplace", "remove", name])
            .map(|_| ()),
        Ok(_) => Ok(()),
        Err(e) => Err(RunError::Failed(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::PluginsField;

    fn spec(source: &str, git_ref: Option<&str>, sub_dir: Option<&str>) -> PluginSourceSpec {
        PluginSourceSpec {
            source: source.into(),
            branch: None,
            git_ref: git_ref.map(str::to_string),
            sub_dir: sub_dir.map(str::to_string),
            plugins: PluginsField::List(vec!["pstack".into()]),
        }
    }

    #[test]
    fn github_source_maps_to_an_https_url_and_the_config_ref() {
        let s = marketplace_args(
            &spec("https://github.com/cursor/plugins", Some("v1"), None),
            Path::new("/cfg"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(s.args, ["https://github.com/cursor/plugins", "--ref", "v1"]);
        assert_eq!(s.git_ref.as_deref(), Some("v1"));
        assert!(s.git);
    }

    #[test]
    fn local_source_is_absolute_with_no_ref_and_git_sub_dir_is_unsupported() {
        let s = marketplace_args(&spec("./mp", None, Some("market")), Path::new("/cfg"))
            .unwrap()
            .unwrap();
        let want: PathBuf = std::path::absolute(Path::new("/cfg/mp/market")).unwrap();
        assert_eq!(s.args, [want.to_string_lossy().as_ref()]);
        assert!(!s.git && s.git_ref.is_none());
        assert!(
            marketplace_args(
                &spec("https://gitlab.com/g/p", None, Some("market")),
                Path::new("/cfg")
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn reads_marketplace_tables_and_plugin_state_from_config() {
        let home = temp_dir("kasetto-codex-read");
        fs::create_dir_all(home.join("plugins/cache/m/a/local")).unwrap();
        let config = home.join("config.toml");
        fs::write(
            &config,
            r#"
[marketplaces.m]
source_type = "git"
source = "https://github.com/o/r.git"
ref = "v1"
last_updated = "x"

[plugins."a@m"]
enabled = true

[plugins."b@m"]

[plugins."c@m"]
enabled = false
"#,
        )
        .unwrap();
        let t = marketplace_table(&config, "m").unwrap().unwrap();
        assert_eq!(t.git_ref.as_deref(), Some("v1"));
        assert!(marketplace_table(&config, "other").unwrap().is_none());
        assert_eq!(plugin_state(&config, "a@m").unwrap(), PluginState::Enabled);
        assert_eq!(plugin_state(&config, "b@m").unwrap(), PluginState::Enabled);
        assert_eq!(plugin_state(&config, "c@m").unwrap(), PluginState::Disabled);
        assert_eq!(plugin_state(&config, "d@m").unwrap(), PluginState::Absent);
        assert!(plugin_cached(&config, "a@m"));
        assert!(!plugin_cached(&config, "b@m"));
        assert_eq!(
            plugin_state(&home.join("missing.toml"), "a@m").unwrap(),
            PluginState::Absent
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn unloadable_plugins_reads_codex_s_own_copy_of_the_marketplace() {
        let home = temp_dir("kasetto-codex-copy");
        let local = home.join("local-market");
        let config = home.join("config.toml");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            &config,
            format!(
                "[marketplaces.g]\nsource_type = \"git\"\nsource = \"https://github.com/o/r.git\"\n\n[marketplaces.l]\nsource_type = \"local\"\nsource = {:?}\n",
                local.to_string_lossy()
            ),
        )
        .unwrap();
        let manifest = |entries: &str| format!(r#"{{ "name": "m", "plugins": [{entries}] }}"#);
        let write = |path: PathBuf, text: String| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        // A git marketplace is read from Codex's clone, and `.agents` wins over `.claude-plugin`
        let clone = home.join(".tmp/marketplaces/g");
        write(
            clone.join(".claude-plugin/marketplace.json"),
            manifest(r#"{ "name": "ignored", "source": { "source": "github", "repo": "o/r" } }"#),
        );
        write(
            clone.join(".agents/plugins/marketplace.json"),
            manifest(
                r#"{ "name": "a", "source": "./a" },
                { "name": "b", "source": { "source": "github", "repo": "o/b" } },
                { "name": "c", "source": { "source": "url", "url": "o/c" } },
                { "name": "d", "source": { "source": "npm", "package": "d" } }"#,
            ),
        );
        let got = unloadable_plugins(&config, "g").unwrap();
        assert_eq!(got, HashSet::from(["b".to_string()]));

        // A local marketplace is read where its table points
        write(
            local.join(".cursor-plugin/marketplace.json"),
            manifest(r#"{ "name": "e", "source": { "source": "git", "url": "o/e" } }"#),
        );
        let got = unloadable_plugins(&config, "l").unwrap();
        assert_eq!(got, HashSet::from(["e".to_string()]));

        // No table, or a table whose copy is missing, says nothing
        assert!(unloadable_plugins(&config, "other").unwrap().is_empty());
        fs::remove_dir_all(&clone).unwrap();
        assert!(unloadable_plugins(&config, "g").unwrap().is_empty());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn parses_marketplace_add_json() {
        let a = parse_marketplace_added(
            r#"{ "marketplaceName": "debug", "installedRoot": "/abs", "alreadyAdded": true }"#,
        )
        .unwrap();
        assert_eq!(a.marketplace_name, "debug");
        assert!(a.already_added);
        assert!(parse_marketplace_added("Added marketplace").is_err());
    }
}
