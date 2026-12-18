//! Module that contains the deserialized `kasetto.yaml` schema: scope, sources, secrets.

use serde::{Deserialize, Serialize};

use super::{Agent, AgentField};
use crate::audit::{AuditThreshold, RiskLevel};

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Scope {
    #[default]
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "project")]
    Project,
}

/// Deserialized `kasetto.yaml`: the full sync request (destination, scope, agents, and sources).
#[derive(Debug, Deserialize)]
pub(crate) struct Config {
    pub destination: Option<String>,
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub agent: Option<AgentField>,
    #[serde(default)]
    pub skills: Vec<SourceSpec>,
    #[serde(default, deserialize_with = "unique_inline_names")]
    pub mcps: Vec<McpSpec>,
    #[serde(default)]
    pub commands: Vec<CommandSourceSpec>,
    #[serde(default)]
    pub instructions: Vec<InstructionSourceSpec>,
    /// The `agents:` key. Named `subagents` here because `Config::agents()` already
    /// returns the target tools from `agent:`.
    #[serde(default, rename = "agents")]
    pub subagents: Vec<AgentSourceSpec>,
    #[serde(default)]
    pub plugins: Vec<PluginSourceSpec>,
    /// Optional secret-injection settings. Carries no secret *values* (it is
    /// committed), only policy and extra credential-file paths.
    #[serde(default)]
    pub secrets: Option<SecretsConfig>,
    /// Optional security-audit policy for the `sync` gate. Absent means the
    /// audit stays advisory (`kasetto audit` only).
    #[serde(default)]
    pub audit: Option<AuditConfig>,
}

/// `audit:` config block, the opt-in `sync` security gate.
///
/// ```yaml
/// audit:
///   fail-on: high             # low | medium | high | critical
///   fail-on-unverified: false # also fail when an asset could not be verified
/// ```
#[derive(Debug, Deserialize, Default)]
pub(crate) struct AuditConfig {
    /// Minimum severity that fails a `sync`. `None` reports nothing during sync.
    /// Shares the CLI's type, so `safe` (or anything else) is a load error.
    #[serde(default, rename = "fail-on", alias = "fail_on")]
    pub fail_on: Option<AuditThreshold>,
    /// Fail closed: an asset the gate cannot verify fails the run instead of
    /// only warning. Only acts when `fail-on` (or `--audit`) turns the gate on.
    #[serde(default, rename = "fail-on-unverified", alias = "fail_on_unverified")]
    pub fail_on_unverified: bool,
}

/// `secrets:` config block. Values live in `credentials.yaml` / env, never here.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct SecretsConfig {
    /// What to do when a `${kst_...}` placeholder can't be resolved. Default `error`.
    #[serde(default)]
    pub on_missing: Option<OnMissing>,
    /// Extra credential files (relative to the config dir, or absolute), searched
    /// after the default `$XDG_CONFIG_HOME/kasetto/credentials.yaml`.
    #[serde(default)]
    pub files: Vec<String>,
    /// KeePass database location for `${kst:kp:...}` refs. Carries no password.
    #[serde(default)]
    pub keepass: Option<KeePassConfig>,
}

/// `secrets.keepass:` block. Locates the KeePass database for `${kst:kp:...}`
/// refs. The master password (if any) comes from `$KST_KEEPASS_PASSWORD` at
/// runtime, never from this committed file.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct KeePassConfig {
    /// Path to the `.kdbx` database (tilde + config-relative paths allowed).
    pub database: String,
    /// Optional key-file used to unlock the database.
    #[serde(default)]
    pub key_file: Option<String>,
}

/// Behavior when a referenced secret can't be resolved.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OnMissing {
    Error,
    Warn,
}

impl Config {
    /// The configured `audit.fail-on` threshold, if any.
    pub(crate) fn audit_fail_on(&self) -> Option<RiskLevel> {
        self.audit
            .as_ref()
            .and_then(|a| a.fail_on)
            .map(AuditThreshold::level)
    }

    /// Whether `audit.fail-on-unverified` is set.
    pub(crate) fn audit_fail_on_unverified(&self) -> bool {
        self.audit.as_ref().is_some_and(|a| a.fail_on_unverified)
    }

    pub(crate) fn agents(&self) -> Vec<Agent> {
        match &self.agent {
            Some(AgentField::One(a)) => vec![*a],
            Some(AgentField::Many(v)) => v.clone(),
            None => vec![],
        }
    }

    pub(crate) fn resolved_scope(&self) -> Scope {
        self.scope.unwrap_or_default()
    }
}

/// Resolve the effective scope: CLI override > config YAML `scope:` field > Global default.
///
/// When a `Config` is already loaded, pass it directly. Otherwise the function
/// reads the default config path (local `kasetto.yaml`, then global XDG config)
/// as a fallback.
///
/// No config file at all resolves to `Global`. A config that exists (or any URL)
/// but fails to load or parse is an error, never a silent switch to `Global`.
pub(crate) fn resolve_scope(
    cli_override: Option<Scope>,
    cfg: Option<&Config>,
) -> crate::error::Result<Scope> {
    if let Some(s) = cli_override {
        return Ok(s);
    }
    if let Some(cfg) = cfg {
        return Ok(cfg.resolved_scope());
    }
    let path = crate::default_config_path();
    if !path.contains("://") && !std::path::Path::new(&path).exists() {
        return Ok(Scope::Global);
    }
    let (cfg, _, _) = crate::fsops::load_config_any(&path)?;
    Ok(cfg.resolved_scope())
}

/// `true` when a sync of `config_path` lands in global scope only by default:
/// no `--global`/`--project`, no `scope:` in the config, and a local file that
/// is not `designated`, the default config the user named
/// ([`crate::designated_config_path`]). That is typically a project's own
/// `kasetto.yaml` missing `scope: project`, which shares the global lock with
/// the global config.
pub(crate) fn scope_defaults_to_global(
    config_path: &str,
    designated: Option<&str>,
    cfg: &Config,
    cli_override: Option<Scope>,
) -> bool {
    if cli_override.is_some() || cfg.scope.is_some() || config_path.contains("://") {
        return false;
    }
    let same_file = |a: &str, b: &str| match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    !designated.is_some_and(|d| same_file(config_path, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_parses_audit_fail_on() {
        let cfg: Config = serde_yaml::from_str("audit:\n  fail-on: high\n").expect("parse");
        assert_eq!(cfg.audit_fail_on(), Some(RiskLevel::High));
        let snake: Config = serde_yaml::from_str("audit:\n  fail_on: critical\n").expect("parse");
        assert_eq!(snake.audit_fail_on(), Some(RiskLevel::Critical));
    }

    #[test]
    fn config_rejects_a_threshold_that_is_not_one() {
        for bad in ["safe", "unknown", "none"] {
            let e = serde_yaml::from_str::<Config>(&format!("audit:\n  fail-on: {bad}\n"))
                .expect_err("a non-threshold must not load")
                .to_string();
            assert!(e.contains(&format!("unknown variant `{bad}`")), "{e}");
            assert!(
                e.contains("expected one of `low`, `medium`, `high`, `critical`"),
                "{e}"
            );
        }
    }

    #[test]
    fn config_parses_fail_on_unverified_and_defaults_it_off() {
        let cfg: Config =
            serde_yaml::from_str("audit:\n  fail-on: high\n  fail-on-unverified: true\n")
                .expect("parse");
        assert!(cfg.audit_fail_on_unverified());
        let snake: Config =
            serde_yaml::from_str("audit:\n  fail_on_unverified: true\n").expect("parse");
        assert!(snake.audit_fail_on_unverified());
        assert_eq!(snake.audit_fail_on(), None);
        let off: Config = serde_yaml::from_str("audit:\n  fail-on: high\n").expect("parse");
        assert!(!off.audit_fail_on_unverified());
        let none: Config = serde_yaml::from_str("skills: []\n").expect("parse");
        assert!(!none.audit_fail_on_unverified());
    }

    #[test]
    fn config_without_a_threshold_keeps_the_gate_off() {
        let cfg: Config = serde_yaml::from_str("skills: []\n").expect("parse");
        assert_eq!(cfg.audit_fail_on(), None);
        let empty: Config = serde_yaml::from_str("audit: {}\n").expect("parse");
        assert_eq!(empty.audit_fail_on(), None);
    }

    #[test]
    fn inline_and_source_mcps_parse_together() {
        let cfg: Config = serde_yaml::from_str("mcps:\n  - name: laptop\n    servers: {gitea: {type: http, url: 'https://example.com/mcp'}}\n  - source: ./pack\n    mcps: '*'\n").unwrap();
        let McpSpec::Inline(inline) = &cfg.mcps[0] else {
            panic!("expected inline")
        };
        assert_eq!(inline.name, "laptop");
        assert_eq!(inline.servers["gitea"]["type"], "http");
        assert!(matches!(cfg.mcps[1], McpSpec::Source(_)));
    }

    #[test]
    fn invalid_mcp_shapes_are_rejected() {
        for entry in [
            "{}",
            "{source: ./pack, mcps: '*', name: laptop, servers: {}}",
            "{name: laptop}",
            "{servers: {}}",
            "{name: laptop, servers: []}",
            "{name: '', servers: {}}",
            "{name: laptop, ref: v1, servers: {}}",
        ] {
            assert!(serde_yaml::from_str::<Config>(&format!("mcps: [{entry}]")).is_err());
        }
        let error = serde_yaml::from_str::<Config>("mcps: [{}]")
            .unwrap_err()
            .to_string();
        assert!(error.contains("either source and mcps, or name and servers"));
    }

    #[test]
    fn duplicate_inline_mcp_names_are_rejected() {
        let error = serde_yaml::from_str::<Config>(
            "mcps:\n  - name: laptop\n    servers: {}\n  - name: laptop\n    servers: {}\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("duplicate inline MCP name `laptop`"),
            "{error}"
        );
    }

    #[test]
    fn mcp_parse_errors_keep_the_entry_path() {
        let yaml = "mcps:\n  - source: ./a\n    mcps: '*'\n  - source: ./b\n    mcps: 5\n";
        let error = serde_yaml::from_str::<Config>(yaml)
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("mcps[1]"), "{error}");
    }

    #[test]
    fn mcp_source_secrets_parse_and_inline_secrets_are_rejected() {
        let cfg: Config = serde_yaml::from_str(
            "mcps: [{source: https://github.com/o/r, mcps: '*', secrets: [kst_a, '${kst:env:B}']}]",
        )
        .unwrap();
        assert_eq!(
            cfg.mcps[0].as_source().map(|s| s.secrets.clone()),
            Some(vec!["kst_a".to_string(), "${kst:env:B}".to_string()])
        );
        let error = serde_yaml::from_str::<Config>(
            "mcps: [{name: x, servers: {s: {url: 'https://a'}}, secrets: [kst_a]}]",
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("`secrets` applies to a source entry"),
            "{error}"
        );
    }

    #[test]
    fn source_mcps_ignore_a_stray_name() {
        let cfg: Config =
            serde_yaml::from_str("mcps: [{source: ./p, mcps: '*', name: x}]").unwrap();
        assert!(cfg.mcps[0].as_source().is_some());
    }

    #[test]
    fn resolve_scope_prefers_cli_override() {
        assert_eq!(
            resolve_scope(Some(Scope::Project), None).unwrap(),
            Scope::Project
        );
        assert_eq!(
            resolve_scope(Some(Scope::Global), None).unwrap(),
            Scope::Global
        );
    }

    // One test owns KASETTO_CONFIG: separate tests would race on the process env
    #[test]
    fn resolve_scope_without_config_arg_reads_default_config() {
        let dir = crate::fsops::temp_dir("kasetto-resolve-scope");
        std::fs::create_dir_all(&dir).unwrap();
        let absent = dir.join("absent.yaml");
        let valid = dir.join("valid.yaml");
        let broken = dir.join("broken.yaml");
        std::fs::write(&valid, "scope: project\nskills: []\n").unwrap();
        std::fs::write(&broken, "scope: project\nskills: []\n: [unclosed\n").unwrap();

        crate::fsops::set_test_env("KASETTO_CONFIG", &absent);
        let absent_scope = resolve_scope(None, None);
        crate::fsops::set_test_env("KASETTO_CONFIG", &valid);
        let valid_scope = resolve_scope(None, None);
        crate::fsops::set_test_env("KASETTO_CONFIG", &broken);
        let broken_scope = resolve_scope(None, None);
        crate::fsops::remove_test_env("KASETTO_CONFIG");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(absent_scope.unwrap(), Scope::Global);
        assert_eq!(valid_scope.unwrap(), Scope::Project);
        let error = broken_scope.unwrap_err().to_string();
        assert!(error.contains("failed to parse config"), "{error}");
    }

    #[test]
    fn only_a_scopeless_local_config_other_than_the_designated_one_defaults_to_global() {
        let dir = crate::fsops::temp_dir("kasetto-scope-default");
        std::fs::create_dir_all(dir.join("project")).unwrap();
        let global = dir.join("global.yaml");
        let project = dir.join("project/kasetto.yaml");
        std::fs::write(&global, "skills: []\n").unwrap();
        std::fs::write(&project, "skills: []\n").unwrap();
        let (global, project) = (global.to_str().unwrap(), project.to_str().unwrap());
        let scopeless: Config = serde_yaml::from_str("skills: []\n").unwrap();
        let scoped: Config = serde_yaml::from_str("scope: global\nskills: []\n").unwrap();
        let defaults = scope_defaults_to_global;

        assert!(defaults(project, Some(global), &scopeless, None));
        assert!(defaults(project, None, &scopeless, None));
        assert!(!defaults(global, Some(global), &scopeless, None));
        // Another spelling of the designated file is the same file
        let dotted = format!("{}/./global.yaml", dir.display());
        assert!(!defaults(&dotted, Some(global), &scopeless, None));
        assert!(!defaults(project, Some(global), &scoped, None));
        assert!(!defaults(
            project,
            Some(global),
            &scopeless,
            Some(Scope::Global)
        ));
        let remote = "https://example.com/team.yaml";
        assert!(!defaults(remote, Some(global), &scopeless, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_commands_parses_wildcard() {
        let yaml = r#"
skills: []
commands:
  - source: https://github.com/me/cmds
    commands: "*"
"#;
        let cfg: Config = serde_yaml::from_str(yaml).expect("parse");
        assert_eq!(cfg.commands.len(), 1);
        assert!(matches!(
            cfg.commands[0].commands,
            CommandsField::Wildcard(_)
        ));
    }

    #[test]
    fn config_commands_parses_plain_strings_and_objects() {
        let yaml = r#"
skills: []
commands:
  - source: https://github.com/me/cmds
    ref: v1.0
    sub-dir: commands
    commands:
      - review-pr
      - name: deploy
        path: ops
"#;
        let cfg: Config = serde_yaml::from_str(yaml).expect("parse");
        assert_eq!(cfg.commands[0].git_ref.as_deref(), Some("v1.0"));
        assert_eq!(cfg.commands[0].sub_dir.as_deref(), Some("commands"));
        let CommandsField::List(ref entries) = cfg.commands[0].commands else {
            panic!("expected list");
        };
        assert_eq!(entries.len(), 2);
        assert!(matches!(&entries[0], CommandEntry::Name(n) if n == "review-pr"));
        assert!(
            matches!(&entries[1], CommandEntry::Obj { name, path: Some(p) } if name == "deploy" && p == "ops")
        );
    }

    #[test]
    fn config_instructions_parses_wildcard() {
        let yaml = r#"
skills: []
instructions:
  - source: https://github.com/me/rules
    instructions: "*"
"#;
        let cfg: Config = serde_yaml::from_str(yaml).expect("parse");
        assert_eq!(cfg.instructions.len(), 1);
        assert!(matches!(
            cfg.instructions[0].instructions,
            InstructionsField::Wildcard(_)
        ));
    }

    #[test]
    fn config_instructions_parses_plain_strings_and_objects() {
        let yaml = r#"
skills: []
instructions:
  - source: https://github.com/me/rules
    ref: v1.0
    sub-dir: instructions
    instructions:
      - style
      - name: security
        path: house
"#;
        let cfg: Config = serde_yaml::from_str(yaml).expect("parse");
        assert_eq!(cfg.instructions[0].git_ref.as_deref(), Some("v1.0"));
        assert_eq!(cfg.instructions[0].sub_dir.as_deref(), Some("instructions"));
        let InstructionsField::List(ref entries) = cfg.instructions[0].instructions else {
            panic!("expected list");
        };
        assert_eq!(entries.len(), 2);
        assert!(matches!(&entries[0], InstructionEntry::Name(n) if n == "style"));
        assert!(
            matches!(&entries[1], InstructionEntry::Obj { name, path: Some(p) } if name == "security" && p == "house")
        );
    }

    #[test]
    fn config_agents_parses_list_and_objects() {
        let cfg: Config = serde_yaml::from_str(
            r#"
agents:
  - source: https://github.com/cursor/plugins
    sub-dir: harness/pstack/claude-code
    agents:
      - poteto-agent
      - name: comment-sicko
        path: extra
"#,
        )
        .unwrap();
        assert_eq!(cfg.subagents.len(), 1);
        let spec = &cfg.subagents[0];
        assert_eq!(spec.sub_dir.as_deref(), Some("harness/pstack/claude-code"));
        let AgentsField::List(ref entries) = spec.agents else {
            panic!("expected list")
        };
        assert_eq!(entries[0].name(), "poteto-agent");
        assert!(
            matches!(&entries[1], AgentEntry::Obj { name, path: Some(p) } if name == "comment-sicko" && p == "extra")
        );
    }

    #[test]
    fn config_plugins_parses_names() {
        let cfg: Config = serde_yaml::from_str(
            "plugins:\n  - source: https://github.com/cursor/plugins\n    ref: v1\n    plugins:\n      - pstack\n",
        )
        .unwrap();
        assert_eq!(cfg.plugins[0].git_ref.as_deref(), Some("v1"));
        assert!(matches!(&cfg.plugins[0].plugins, PluginsField::List(n) if n == &["pstack"]));
    }

    #[test]
    fn config_commands_supports_sub_dir_alias() {
        let yaml = r#"
skills: []
commands:
  - source: https://github.com/me/cmds
    sub_dir: nested/commands
    commands: "*"
"#;
        let cfg: Config = serde_yaml::from_str(yaml).expect("parse");
        assert_eq!(cfg.commands[0].sub_dir.as_deref(), Some("nested/commands"));
    }
}

/// A skill source: where to fetch from and which skills to install.
#[derive(Debug, Deserialize)]
pub(crate) struct SourceSpec {
    pub source: String,
    pub branch: Option<String>,
    /// Pin to a git tag, commit SHA, or any ref. Takes priority over `branch`.
    /// When set, no main/master fallback is attempted.
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    /// Optional subdirectory inside the source repo/path to use as the skill root.
    /// Supports both `sub-dir` and `sub_dir` YAML keys.
    #[serde(default, rename = "sub-dir", alias = "sub_dir")]
    pub sub_dir: Option<String>,
    pub skills: SkillsField,
}

/// What the user specified to identify a version of the source.
pub(crate) enum GitPin {
    /// Explicit ref (tag, SHA, etc.) -- no fallback.
    Ref(String),
    /// Explicit branch name -- no fallback.
    Branch(String),
    /// Nothing specified -- try "main", fall back to "master".
    Default,
}

impl SourceSpec {
    /// Resolve the effective git pin: `ref` > `branch` > default.
    pub(crate) fn git_pin(&self) -> GitPin {
        if let Some(r) = &self.git_ref {
            GitPin::Ref(r.clone())
        } else if let Some(b) = &self.branch {
            GitPin::Branch(b.clone())
        } else {
            GitPin::Default
        }
    }

    /// Same label `source::materialize_source` records as `source_revision`
    /// for this spec. Used by the `needs_fetch` paths to detect when a user
    /// retargeted a source (changed `ref` / `branch`) so we don't skip the
    /// fetch just because the old destination still hashes correctly.
    pub(crate) fn expected_revision(&self) -> String {
        if !self.source.contains("://") {
            return "local".into();
        }
        match self.git_pin() {
            GitPin::Ref(r) => format!("ref:{r}"),
            GitPin::Branch(b) => format!("branch:{b}"),
            GitPin::Default => "branch:main".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "RawMcpSpec")]
pub(crate) enum McpSpec {
    Source(McpSourceSpec),
    Inline(InlineMcpSpec),
}

impl McpSpec {
    pub(crate) fn as_source(&self) -> Option<&McpSourceSpec> {
        match self {
            Self::Source(src) => Some(src),
            Self::Inline(_) => None,
        }
    }
}

fn unique_inline_names<'de, D>(deserializer: D) -> Result<Vec<McpSpec>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mcps = Vec::<McpSpec>::deserialize(deserializer)?;
    let mut names = std::collections::HashSet::new();
    for spec in &mcps {
        if let McpSpec::Inline(inline) = spec
            && !names.insert(&inline.name)
        {
            return Err(serde::de::Error::custom(format!(
                "duplicate inline MCP name `{}`",
                inline.name
            )));
        }
    }
    Ok(mcps)
}

// Deserialized field by field, not through `serde_yaml::Value`, so errors keep their `mcps[i]` path
#[derive(Deserialize)]
struct RawMcpSpec {
    source: Option<String>,
    branch: Option<String>,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    mcps: Option<McpsField>,
    name: Option<String>,
    servers: Option<serde_json::Map<String, serde_json::Value>>,
    secrets: Option<Vec<String>>,
}

impl TryFrom<RawMcpSpec> for McpSpec {
    type Error = &'static str;

    fn try_from(raw: RawMcpSpec) -> Result<Self, Self::Error> {
        match (raw.source, raw.mcps, raw.name, raw.servers) {
            (Some(source), Some(mcps), _, None) => Ok(Self::Source(McpSourceSpec {
                source,
                branch: raw.branch,
                git_ref: raw.git_ref,
                mcps,
                secrets: raw.secrets.unwrap_or_default(),
            })),
            (None, None, Some(_), Some(_)) if raw.secrets.is_some() => Err(
                "`secrets` applies to a source entry; an inline entry resolves its own placeholders",
            ),
            (None, None, Some(name), Some(servers))
                if !name.is_empty() && raw.branch.is_none() && raw.git_ref.is_none() =>
            {
                Ok(Self::Inline(InlineMcpSpec { name, servers }))
            }
            _ => Err("MCP entry must contain either source and mcps, or name and servers"),
        }
    }
}

pub(crate) const INLINE_SOURCE: &str = "<inline>";

#[derive(Debug)]
pub(crate) struct InlineMcpSpec {
    pub name: String,
    pub servers: serde_json::Map<String, serde_json::Value>,
}

/// An MCP source: where to fetch from and which MCP servers to install.
#[derive(Debug, Deserialize)]
pub(crate) struct McpSourceSpec {
    pub source: String,
    pub branch: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    /// Mirrors `skills[].skills`: `"*"` to discover all, or a list of names / `{ name, path }`.
    pub mcps: McpsField,
    /// Secret placeholders a remote pack from this source may resolve, as
    /// written in the pack (`kst_vercel_token`, `${kst:env:VERCEL_TOKEN}`). A
    /// remote pack's server that references anything else is skipped, so a
    /// third-party pack cannot choose which secret to send where.
    pub secrets: Vec<String>,
}

impl McpSourceSpec {
    pub(crate) fn as_source_spec(&self) -> SourceSpec {
        SourceSpec {
            source: self.source.clone(),
            branch: self.branch.clone(),
            git_ref: self.git_ref.clone(),
            sub_dir: None,
            skills: SkillsField::Wildcard("*".to_string()),
        }
    }
}

/// The `mcps` field on an `McpSourceSpec`. Mirrors `SkillsField` exactly.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum McpsField {
    /// `mcps: "*"` discovers all MCP files in the source.
    Wildcard(String),
    /// `mcps: [...]` is an explicit list of names or `{ name, path }` objects.
    List(Vec<McpEntry>),
}

/// One entry in `mcps[].mcps`. Mirrors `SkillTarget`.
///
/// - Plain string `"github"` → `mcps/github.json`
/// - Object `{ name: github, path: tools }` → `tools/github.json`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum McpEntry {
    Name(String),
    Obj { name: String, path: Option<String> },
}

/// A command source: where to fetch from and which slash commands to install.
#[derive(Debug, Deserialize)]
pub(crate) struct CommandSourceSpec {
    pub source: String,
    pub branch: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    #[serde(default, rename = "sub-dir", alias = "sub_dir")]
    pub sub_dir: Option<String>,
    pub commands: CommandsField,
}

impl CommandSourceSpec {
    pub(crate) fn as_source_spec(&self) -> SourceSpec {
        SourceSpec {
            source: self.source.clone(),
            branch: self.branch.clone(),
            git_ref: self.git_ref.clone(),
            sub_dir: self.sub_dir.clone(),
            skills: SkillsField::Wildcard("*".to_string()),
        }
    }
}

/// The `commands` field on a `CommandSourceSpec`. Mirrors `McpsField` / `SkillsField`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum CommandsField {
    Wildcard(String),
    List(Vec<CommandEntry>),
}

/// One entry in `commands[].commands`. Mirrors `McpEntry`.
///
/// - Plain string `"review-pr"` → resolves through `discover_commands` (namespaced names)
/// - Object `{ name: deploy, path: ops }` → `<path>/<name>.md`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum CommandEntry {
    Name(String),
    Obj { name: String, path: Option<String> },
}

/// A instructions source: where to fetch from and which instruction files to install.
#[derive(Debug, Deserialize)]
pub(crate) struct InstructionSourceSpec {
    pub source: String,
    pub branch: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    #[serde(default, rename = "sub-dir", alias = "sub_dir")]
    pub sub_dir: Option<String>,
    pub instructions: InstructionsField,
}

impl InstructionSourceSpec {
    pub(crate) fn as_source_spec(&self) -> SourceSpec {
        SourceSpec {
            source: self.source.clone(),
            branch: self.branch.clone(),
            git_ref: self.git_ref.clone(),
            sub_dir: self.sub_dir.clone(),
            skills: SkillsField::Wildcard("*".to_string()),
        }
    }
}

/// The `instructions` field on a `InstructionSourceSpec`. Mirrors `CommandsField`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum InstructionsField {
    Wildcard(String),
    List(Vec<InstructionEntry>),
}

/// One entry in `instructions[].instructions`. Mirrors `CommandEntry`.
///
/// - Plain string `"style"` → resolves through `discover_instructions` (namespaced names)
/// - Object `{ name: style, path: house }` → `<path>/style.{md,mdc}`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum InstructionEntry {
    Name(String),
    Obj { name: String, path: Option<String> },
}

/// A subagent source: where to fetch from and which subagents to install.
#[derive(Debug, Deserialize)]
pub(crate) struct AgentSourceSpec {
    pub source: String,
    pub branch: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    #[serde(default, rename = "sub-dir", alias = "sub_dir")]
    pub sub_dir: Option<String>,
    pub agents: AgentsField,
}

impl AgentSourceSpec {
    pub(crate) fn as_source_spec(&self) -> SourceSpec {
        SourceSpec {
            source: self.source.clone(),
            branch: self.branch.clone(),
            git_ref: self.git_ref.clone(),
            sub_dir: self.sub_dir.clone(),
            skills: SkillsField::Wildcard("*".to_string()),
        }
    }
}

/// The `agents` field on an `AgentSourceSpec`. Mirrors `CommandsField`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum AgentsField {
    Wildcard(String),
    List(Vec<AgentEntry>),
}

/// One entry in `agents[].agents`. Mirrors `CommandEntry`, minus namespacing:
/// subagent directories are flat in most tools.
///
/// - Plain string `"reviewer"` -> `agents/reviewer.md`
/// - Object `{ name: reviewer, path: team }` -> `team/reviewer.md`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum AgentEntry {
    Name(String),
    Obj { name: String, path: Option<String> },
}

impl AgentEntry {
    pub(crate) fn name(&self) -> &str {
        match self {
            AgentEntry::Name(n) => n,
            AgentEntry::Obj { name, .. } => name,
        }
    }
}

/// A plugin marketplace source: a repository holding `.claude-plugin/marketplace.json`,
/// and which of its plugins to enable. Claude Code fetches the plugins itself.
#[derive(Debug, Deserialize)]
pub(crate) struct PluginSourceSpec {
    pub source: String,
    pub branch: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    /// Directory holding `.claude-plugin/marketplace.json`, when it is not the
    /// repository root.
    #[serde(default, rename = "sub-dir", alias = "sub_dir")]
    pub sub_dir: Option<String>,
    pub plugins: PluginsField,
}

impl PluginSourceSpec {
    pub(crate) fn as_source_spec(&self) -> SourceSpec {
        SourceSpec {
            source: self.source.clone(),
            branch: self.branch.clone(),
            git_ref: self.git_ref.clone(),
            sub_dir: self.sub_dir.clone(),
            skills: SkillsField::Wildcard("*".to_string()),
        }
    }
}

/// The `plugins` field on a `PluginSourceSpec`: `"*"` for every plugin in the
/// marketplace, or a list of marketplace entry names.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum PluginsField {
    Wildcard(String),
    List(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum SkillsField {
    Wildcard(String),
    List(Vec<SkillTarget>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum SkillTarget {
    Name(String),
    Obj { name: String, path: Option<String> },
}
