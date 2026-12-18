//! Module that contains the clap command-line interface definition.

use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

use crate::audit::AuditThreshold;
use crate::model::Scope;

#[derive(Parser)]
#[command(
    name = "kasetto",
    version,
    styles = crate::colors::clap_styles(),
    // No `long_about`: it only restated `about` with an article and a period,
    // so `--help` and `-h` opened on different sentences
    about = "Declarative AI agent environment manager, written in Rust",
    after_help = crate::cli_examples!(
        "kst",
        "kst sync --config https://example.com/kasetto.yaml --verbose",
        "kst init",
        "kst list",
        "kst doctor",
    )
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

/// Shared scope flags available on commands that operate on installed assets.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct ScopeArgs {
    #[arg(long, conflicts_with = "global")]
    #[arg(help = "install into the current project")]
    pub project: bool,
    #[arg(long, conflicts_with = "project")]
    #[arg(help = "install globally (default)")]
    pub global: bool,
}

impl ScopeArgs {
    /// CLI scope override (if any). Returns `None` when neither flag is set.
    pub(crate) fn scope_override(&self) -> Option<Scope> {
        if self.project {
            Some(Scope::Project)
        } else if self.global {
            Some(Scope::Global)
        } else {
            None
        }
    }
}

/// Shared output flags for commands that print to the terminal (matches `sync` where applicable).
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct OutputArgs {
    #[arg(short = 'q', long, action = ArgAction::Count, global = false)]
    #[arg(help = "suppress non-error output (repeat for stricter silence)")]
    pub quiet: u8,
    #[arg(long, value_name = "WHEN", default_value_t = ColorMode::Auto)]
    #[arg(help = "when to emit colors: auto, always, never")]
    pub color: ColorMode,
    #[arg(long, hide = true)]
    #[arg(help = "[deprecated] alias for --color never")]
    pub plain: bool,
}

impl OutputArgs {
    pub(crate) fn is_quiet(&self) -> bool {
        self.quiet > 0
    }

    /// Resolve color flags to an effective `plain` boolean.
    /// Sets `CLICOLOR_FORCE=1` for `--color always` and prints a one-line
    /// deprecation warning to stderr when the legacy `--plain` flag is used.
    pub(crate) fn resolve_plain(&self) -> bool {
        resolve_plain(self.plain, self.color)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
#[clap(rename_all = "lowercase")]
pub(crate) enum ListKind {
    #[default]
    All,
    Skills,
    Mcps,
    Commands,
    Instructions,
    Agents,
    Plugins,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
#[clap(rename_all = "lowercase")]
pub(crate) enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

impl std::fmt::Display for ColorMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ColorMode::Auto => "auto",
            ColorMode::Always => "always",
            ColorMode::Never => "never",
        })
    }
}

#[derive(Args, Clone, Debug, Default)]
pub(crate) struct SyncArgs {
    #[arg(long, num_args = 1.., action = ArgAction::Append, value_name = "CONFIG")]
    #[arg(
        help = "config path or HTTP(S) URL; repeat to sync several configs",
        long_help = "Configuration location. Supports:\n- local file path\n- HTTP(S) URL to a YAML config file\n\nWhen omitted, kasetto checks defaults in this order:\n1) $KASETTO_CONFIG env var\n2) ./kasetto.yaml\n3) source: key in $XDG_CONFIG_HOME/kasetto/config.yaml\n4) $XDG_CONFIG_HOME/kasetto/kasetto.yaml (or ~/.config/kasetto/kasetto.yaml)\n\nRepeat the flag, or pass several paths after it, to sync several configs in one run (for example your global config and a few projects). Each syncs as its own unit, in its own scope, with its own lock and cleanup. Every config loads before any syncs, and two that would share a lock are refused. A unit that fails is reported and the rest still sync; the run exits non-zero if any failed."
    )]
    pub config: Vec<String>,
    #[arg(long)]
    #[arg(help = "preview actions without changing files")]
    pub dry_run: bool,
    #[arg(short = 'q', long, action = ArgAction::Count)]
    #[arg(help = "suppress non-error output (repeat for stricter silence)")]
    pub quiet: u8,
    #[arg(long)]
    #[arg(help = "print final report as JSON")]
    pub json: bool,
    #[arg(long, value_name = "WHEN", default_value_t = ColorMode::Auto)]
    #[arg(help = "when to emit colors: auto, always, never")]
    pub color: ColorMode,
    #[arg(long, hide = true)]
    #[arg(help = "[deprecated] alias for --color never")]
    pub plain: bool,
    #[arg(short = 'v', long, action = ArgAction::Count)]
    #[arg(help = "increase output detail (-v, -vv, -vvv)")]
    pub verbose: u8,
    #[arg(long, short = 'u', num_args = 0.., value_name = "NAME")]
    #[arg(
        help = "re-resolve branch/default sources and rewrite locked hashes",
        long_help = "Re-resolve moving refs (branches/default HEAD) and rewrite the locked hash + revision.\n\nWith no value (--update), updates every source. Pass one or more asset names (--update foo bar) to re-resolve only the sources providing them; a name can be a skill, MCP, command, instruction, subagent, or plugin. All other sources are honored from the lock.\n\nUpdating one asset from a multi-asset source re-resolves that whole source."
    )]
    pub update: Option<Vec<String>>,
    #[arg(long)]
    #[arg(
        help = "re-resolve every local-path source without naming skills",
        long_help = "Re-resolve every local directory source (a `source:` that is a filesystem path rather than a URL) and rewrite its locked hash, without enumerating skill names.\n\nRemote sources stay honored from the lock. Combine with --update <name>... to also re-resolve named remote skills in the same run."
    )]
    pub update_local: bool,
    #[arg(long, visible_alias = "frozen")]
    #[arg(help = "fail if the lock cannot satisfy the config; never fetch (CI-friendly)")]
    pub locked: bool,
    #[arg(long)]
    #[arg(
        help = "warn instead of failing when a ${kst_...} secret can't be resolved",
        long_help = "By default an unresolved `${kst_name}` placeholder in an MCP config marks that entry broken and exits non-zero. With this flag, kasetto warns and writes the literal placeholder instead."
    )]
    pub allow_missing_secrets: bool,
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "high")]
    #[arg(conflicts_with = "no_audit")]
    #[arg(
        help = "fail the run if an installed skill or MCP server is at or above LEVEL (default: high)",
        long_help = "Audit the synced skills and MCP servers after installing them and exit non-zero if any meets or exceeds LEVEL (low, medium, high, critical; `--audit` alone means high). Overrides `audit.fail-on` from the config.\n\nAn asset that cannot be verified (skills.sh unreachable, a non-github.com skill source, no audit yet) only warns unless `--fail-on-unverified` or `audit.fail-on-unverified` is set. See `kst audit` for the full report."
    )]
    pub audit: Option<AuditThreshold>,
    #[arg(long = "no-audit", conflicts_with = "audit")]
    #[arg(help = "skip the security gate even if audit.fail-on is configured")]
    pub no_audit: bool,
    #[arg(long = "fail-on-unverified")]
    #[arg(
        help = "also fail the gate when an asset could not be verified (needs --audit or audit.fail-on)",
        long_help = "Make the security gate fail closed: an asset whose verdict could not be fetched or classified fails the run instead of only warning. Only acts when the gate runs, so pair it with `--audit` or a configured `audit.fail-on`; `--no-audit` still skips everything."
    )]
    pub fail_on_unverified: bool,
    #[command(flatten)]
    pub scope: ScopeArgs,
}

impl SyncArgs {
    /// `true` when `--update` was passed (with or without names).
    pub(crate) fn update_active(&self) -> bool {
        self.update.is_some()
    }

    /// The explicit skill names passed to `--update <name>...` (empty for `--update` alone).
    pub(crate) fn update_only(&self) -> Vec<String> {
        self.update.clone().unwrap_or_default()
    }

    pub(crate) fn is_quiet(&self) -> bool {
        self.quiet > 0
    }

    pub(crate) fn verbosity(&self) -> u8 {
        self.verbose
    }

    pub(crate) fn resolve_plain(&self) -> bool {
        resolve_plain(self.plain, self.color)
    }
}

/// Apply color-flag side effects (CLICOLOR_FORCE for `always`, NO_COLOR for
/// `never`, deprecation warning for the legacy `--plain`) and return the
/// effective `plain` value. A resolved `plain` always clears CLICOLOR_FORCE,
/// so the two variables can never disagree about the same run.
///
/// The resolved choice is mirrored into the environment because not every
/// surface receives the flag: `lock` and the top-level error handler decide
/// color from `color_stdout_enabled` / `color_stderr_enabled`, which read the
/// environment. Without the mirror, `--color never` still colored them.
///
/// The environment writes here are not proven sound. `app::dispatch` spawns
/// the update-check worker before this runs, and that worker's DNS lookup goes
/// through libc `getaddrinfo`, which glibc lets read the environment without
/// std's env lock. The race predates edition 2024, which only made it visible
/// by marking `set_var` and `remove_var` unsafe.
fn resolve_plain(plain_flag: bool, color: ColorMode) -> bool {
    let plain = match color {
        ColorMode::Always => {
            // SAFETY: not fully upheld, see `resolve_plain`
            #[allow(unsafe_code)]
            unsafe {
                std::env::set_var("CLICOLOR_FORCE", "1");
            }
            plain_flag
        }
        ColorMode::Never => true,
        ColorMode::Auto => plain_flag,
    };
    if plain {
        // Both probes check CLICOLOR_FORCE first, so it would outrank NO_COLOR
        // SAFETY: not fully upheld, see `resolve_plain`
        #[allow(unsafe_code)]
        unsafe {
            std::env::remove_var("CLICOLOR_FORCE");
            std::env::set_var("NO_COLOR", "1");
        }
    }
    if plain_flag {
        crate::ui::eprint_warn("--plain is deprecated; use --color never instead", plain);
    }
    plain
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    #[command(
        about = "Create a starter config file",
        long_about = "Writes a commented template you can edit before running sync.\n\nBy default, writes ./kasetto.yaml. With --global, writes $XDG_CONFIG_HOME/kasetto/kasetto.yaml (or ~/.config/kasetto/kasetto.yaml).\n\nIf the target file already exists, you are prompted to overwrite (TTY) unless `--force` is set.",
        after_help = crate::cli_examples!(
            "kst init",
            "kst init --global",
            "kst init --force",
        )
    )]
    Init {
        #[arg(short, long)]
        #[arg(help = "overwrite an existing config file without prompting")]
        force: bool,
        #[arg(long)]
        #[arg(help = "write global config to $XDG_CONFIG_HOME/kasetto/kasetto.yaml")]
        global: bool,
    },
    #[command(
        about = "Sync configured assets into your agents",
        long_about = "Read configuration, discover the requested skills, MCPs, commands, instructions, subagents, and plugins, then install/update/remove local copies so destinations match config.\n\nUse --dry-run to preview changes without modifying files.",
        after_help = crate::cli_examples!(
            "kst sync",
            "kst sync --update",
            "kst sync --update-local",
            "kst sync --locked",
            "kst sync --dry-run --verbose",
            "kst sync --config https://example.com/kasetto.yaml",
        )
    )]
    Sync {
        #[command(flatten)]
        sync: SyncArgs,
    },
    #[command(
        about = "Add a source to the config and sync it",
        long_about = "Append a skill/MCP/command/instruction/subagent/plugin source to your local kasetto.yaml (preserving comments), then run a sync to install it.\n\nUse the kind-tagged flags --skill / --mcp / --command / --instruction / --agent / --plugin (each repeatable) to name entries; a single add can touch several lists at once when a repository ships more than one kind. A lone `*` value (e.g. --skill \"*\") is a wildcard. With no kind flags, the source is added as `skills: \"*\"`.\n\nThe source may be a repository URL or a deep blob/tree browse URL; the latter is decomposed into source + ref/branch + sub-dir (and the skill name for a SKILL.md link). Explicit --ref / --branch / --sub-dir override the derived pieces.\n\nThe source is fetched once up front to verify it resolves (skip with --no-verify). Use --no-sync to edit the config without installing.",
        after_help = crate::cli_examples!(
            "kst add https://github.com/example/skill-pack",
            "kst add https://github.com/example/pack@v2.0",
            "kst add https://github.com/example/pack --skill alpha --skill beta",
            "kst add https://github.com/example/pack --skill find --mcp github --command review",
            "kst add https://github.com/org/repo/blob/main/skills/personal/edit-article/SKILL.md",
            "kst add https://github.com/example/pack --dry-run",
            "kst add https://github.com/example/pack --ref v2.0 --no-sync",
        )
    )]
    Add {
        #[arg(value_name = "SOURCE")]
        #[arg(help = "repo URL, deep blob/tree URL, local path, or SOURCE@REF shorthand")]
        source: String,
        #[arg(long = "skill", value_name = "NAME")]
        #[arg(help = "skill name to add (repeatable; \"*\" for all)")]
        skill: Vec<String>,
        #[arg(long = "mcp", value_name = "NAME")]
        #[arg(help = "MCP name to add (repeatable; \"*\" for all)")]
        mcp: Vec<String>,
        #[arg(long = "command", value_name = "NAME")]
        #[arg(help = "command name to add (repeatable; \"*\" for all)")]
        command: Vec<String>,
        #[arg(long = "instruction", value_name = "NAME")]
        #[arg(help = "instruction name to add (repeatable; \"*\" for all)")]
        instruction: Vec<String>,
        #[arg(long = "agent", value_name = "NAME")]
        #[arg(help = "subagent name to add (repeatable; \"*\" for all)")]
        agent: Vec<String>,
        #[arg(long = "plugin", value_name = "NAME")]
        #[arg(help = "plugin name to add (repeatable; \"*\" for all)")]
        plugin: Vec<String>,
        #[arg(long = "ref", value_name = "REF", conflicts_with = "branch")]
        #[arg(help = "pin to a git tag, commit SHA, or ref")]
        git_ref: Option<String>,
        #[arg(long, value_name = "BRANCH", conflicts_with = "git_ref")]
        #[arg(help = "track a specific branch")]
        branch: Option<String>,
        #[arg(long = "sub-dir", value_name = "DIR")]
        #[arg(help = "subdirectory inside the source to use as the root")]
        sub_dir: Option<String>,
        #[arg(long, value_name = "PATH")]
        #[arg(help = "config file to edit (default: ./kasetto.yaml)")]
        config: Option<String>,
        #[arg(long = "no-verify")]
        #[arg(help = "skip the upfront fetch that validates the source")]
        no_verify: bool,
        #[arg(long = "no-sync")]
        #[arg(help = "edit the config without installing")]
        no_sync: bool,
        #[arg(long)]
        #[arg(help = "preview edits without writing the config or syncing")]
        dry_run: bool,
        #[arg(long, visible_alias = "frozen")]
        #[arg(help = "during the follow-up sync, never fetch; honor the lock")]
        locked: bool,
        #[arg(long)]
        #[arg(help = "print the edit summary as JSON")]
        json: bool,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        visible_alias = "rm",
        about = "Remove a source or named entries from the config and prune them",
        long_about = "Delete entries from your local kasetto.yaml (preserving comments), then run a sync so the now-unconfigured assets are removed from disk and the lock.\n\nMirrors `add`: the kind-tagged flags --skill / --mcp / --command / --instruction / --agent / --plugin (each repeatable) name entries to subtract from a list; when the last name goes, the whole entry is dropped. A lone `*` value (e.g. --mcp \"*\") drops that kind's whole entry. With no kind flags, the source is removed from every list it appears in.\n\nThe source may be a repository URL or a deep blob/tree browse URL. When multiple entries share a source URL, pass --ref or --branch to pick one. Use --no-sync to edit the config without pruning.",
        after_help = crate::cli_examples!(
            "kst remove https://github.com/example/skill-pack",
            "kst remove https://github.com/example/pack@v2.0",
            "kst remove https://github.com/example/pack --skill find-skills",
            "kst remove https://github.com/example/repo --mcp github --command review",
            "kst remove https://github.com/example/pack --mcp \"*\"",
            "kst remove https://github.com/example/pack --dry-run",
            "kst rm ./local/pack --no-sync",
        )
    )]
    Remove {
        #[arg(value_name = "SOURCE")]
        #[arg(help = "repo URL, deep blob/tree URL, local path, or SOURCE@REF shorthand")]
        source: String,
        #[arg(long = "skill", value_name = "NAME")]
        #[arg(help = "skill name to remove (repeatable; \"*\" drops the whole entry)")]
        skill: Vec<String>,
        #[arg(long = "mcp", value_name = "NAME")]
        #[arg(help = "MCP name to remove (repeatable; \"*\" drops the whole entry)")]
        mcp: Vec<String>,
        #[arg(long = "command", value_name = "NAME")]
        #[arg(help = "command name to remove (repeatable; \"*\" drops the whole entry)")]
        command: Vec<String>,
        #[arg(long = "instruction", value_name = "NAME")]
        #[arg(help = "instruction name to remove (repeatable; \"*\" drops the whole entry)")]
        instruction: Vec<String>,
        #[arg(long = "agent", value_name = "NAME")]
        #[arg(help = "subagent name to remove (repeatable; \"*\" drops the whole entry)")]
        agent: Vec<String>,
        #[arg(long = "plugin", value_name = "NAME")]
        #[arg(help = "plugin name to remove (repeatable; \"*\" drops the whole entry)")]
        plugin: Vec<String>,
        #[arg(long = "ref", value_name = "REF", conflicts_with = "branch")]
        #[arg(help = "disambiguate by pinned ref")]
        git_ref: Option<String>,
        #[arg(long, value_name = "BRANCH", conflicts_with = "git_ref")]
        #[arg(help = "disambiguate by tracked branch")]
        branch: Option<String>,
        #[arg(long = "sub-dir", value_name = "PATH")]
        #[arg(help = "disambiguate by sub-dir (or pass a deep blob/tree URL)")]
        sub_dir: Option<String>,
        #[arg(long, value_name = "PATH")]
        #[arg(help = "config file to edit (default: ./kasetto.yaml)")]
        config: Option<String>,
        #[arg(long = "no-sync")]
        #[arg(help = "edit the config without pruning installed assets")]
        no_sync: bool,
        #[arg(long)]
        #[arg(help = "preview edits without writing the config or pruning")]
        dry_run: bool,
        #[arg(long, visible_alias = "frozen")]
        #[arg(help = "during the follow-up sync, never fetch; honor the lock")]
        locked: bool,
        #[arg(long)]
        #[arg(help = "print the edit summary as JSON")]
        json: bool,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        about = "Resolve the config and pin it into kasetto.lock",
        long_about = "Re-resolve every source (re-resolving moving refs like `--update`) and write kasetto.lock, without installing to destinations.\n\nSkill, command, instruction, subagent, MCP, and plugin entries are pinned from the source exactly as a sync records them, so the lock is immediately usable with `sync --locked`. An entry whose source left the config drops out, except a plugin's, which the next sync removes the plugin by.",
        after_help = crate::cli_examples!(
            "kst lock",
            "kst lock --check",
            "kst lock --upgrade-package alpha --upgrade-package beta",
            "kst lock --project",
            "kst lock --config https://example.com/kasetto.yaml",
        )
    )]
    Lock {
        #[arg(long, value_name = "PATH")]
        #[arg(help = "config path or HTTP(S) URL")]
        config: Option<String>,
        #[arg(long)]
        #[arg(help = "print the result as JSON")]
        json: bool,
        #[arg(long, visible_aliases = ["locked", "frozen"])]
        #[arg(help = "verify the lock matches the config without writing (exit 1 on drift)")]
        check: bool,
        #[arg(
            long = "upgrade-package",
            short = 'P',
            value_name = "NAME",
            num_args = 1..,
        )]
        #[arg(
            help = "only re-resolve sources providing these assets",
            long_help = "Restrict the re-resolve to sources that provide NAME per the existing lock: a skill, command, instruction, subagent, MCP, or plugin name (an MCP file also answers to its stem). Every other source's lock entries are carried over unchanged."
        )]
        upgrade_package: Vec<String>,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        about = "List installed skills, MCPs, commands, instructions, subagents, and plugins",
        long_about = "Read installed assets from the lock file and print them as plain tables.\n\nFilter the output with `--type skills|mcps|commands|instructions|agents|plugins|all` (default: all). Use --json for scripting.",
        after_help = crate::cli_examples!(
            "kst list",
            "kst list --type skills",
            "kst list --json",
        )
    )]
    List {
        #[arg(long)]
        #[arg(help = "print installed assets as JSON")]
        json: bool,
        #[arg(long = "type", value_enum, default_value_t = ListKind::All)]
        #[arg(help = "limit output to one asset kind")]
        kind: ListKind,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        about = "Check installed skills and MCP servers for security risks",
        long_about = "Report a severity for every installed skill and MCP server in the scope's lock. Read-only: it never changes files or the lock.\n\nSkills take the verdicts skills.sh publishes from several independent partners (Snyk, Socket, Gen Agent Trust Hub, ...); the headline is the worst one and --verbose shows each. These verdicts are repo-level, not pinned to your locked commit, and only github.com sources are indexed.\n\nMCP servers are checked offline for risky launch options (plain-http remotes, disabled TLS checks, piped install scripts, privileged containers, unpinned packages) and the npm or PyPI package they run is looked up on OSV, which includes known malicious packages.\n\nLookups are cached for 24h; pass --refresh to re-fetch, or set KASETTO_NO_CACHE to bypass the cache.",
        after_help = crate::cli_examples!(
            "kst audit",
            "kst audit --verbose",
            "kst audit --fail-on high",
            "kst audit --fail-on high --fail-on-unverified",
            "kst audit pdf github --json",
        )
    )]
    Audit {
        #[arg(value_name = "NAME")]
        #[arg(help = "limit the audit to these skills, MCP servers, or MCP packs (default: all)")]
        names: Vec<String>,
        #[arg(long)]
        #[arg(help = "print the audit as JSON")]
        json: bool,
        #[arg(long)]
        #[arg(help = "bypass the 24h cache and re-fetch every verdict")]
        refresh: bool,
        #[arg(short = 'v', long)]
        #[arg(help = "show every provider's verdict, not only the worst")]
        verbose: bool,
        #[arg(long, value_name = "LEVEL")]
        #[arg(help = "exit non-zero if any asset is at or above LEVEL")]
        fail_on: Option<AuditThreshold>,
        #[arg(long = "fail-on-unverified")]
        #[arg(
            help = "exit non-zero if any asset could not be verified (works with or without --fail-on)"
        )]
        fail_on_unverified: bool,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        about = "Run local diagnostics",
        long_about = "Inspect local kasetto setup, including version, manifest path, active installation paths, an inventory of installed skills, MCP servers, commands, instructions, subagents, and plugins, plugins no longer enabled in their settings files, and any failed installs from the latest sync report.",
        after_help = crate::cli_examples!("kst doctor", "kst doctor --json",)
    )]
    Doctor {
        #[arg(long)]
        #[arg(help = "print diagnostic output as JSON")]
        json: bool,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },

    #[command(
        about = "Remove every installed asset for the scope",
        long_about = "Remove all installed skills, MCP server configurations, commands, instructions, subagents, and plugins, resetting the lock file.",
        after_help = crate::cli_examples!("kst clean", "kst clean --dry-run",)
    )]
    Clean {
        #[arg(long)]
        #[arg(help = "preview what would be removed")]
        dry_run: bool,
        #[arg(long)]
        #[arg(help = "print output as JSON")]
        json: bool,
        #[command(flatten)]
        output: OutputArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    #[command(
        name = "self",
        about = "Manage this kasetto installation",
        long_about = "Update the running binary from GitHub releases, or uninstall kasetto and remove local config and data.",
        after_help = crate::cli_examples!(
            "kst self update",
            "kst self update --json",
            "kst self uninstall",
            "kst self uninstall --yes",
        )
    )]
    ManageSelf {
        #[command(subcommand)]
        action: SelfAction,
    },
    #[command(
        about = "Generate shell completions",
        long_about = "Generate shell completion scripts for kasetto.\n\nThe output is written to stdout so it can be sourced directly or redirected to a file.",
        after_help = crate::cli_examples!(
            "kst completions bash",
            "kst completions zsh",
            "kst completions fish",
            "kst completions powershell",
        )
    )]
    Completions {
        #[arg(help = "target shell")]
        shell: Shell,
    },
}

#[derive(Subcommand)]
pub(crate) enum SelfAction {
    #[command(
        about = "Update kasetto to the latest release",
        long_about = "Check GitHub for the latest kasetto release. If a newer version is available, download the matching binary and replace the current executable in-place.",
        after_help = crate::cli_examples!("kst self update", "kst self update --json",)
    )]
    Update {
        #[arg(long)]
        #[arg(help = "print update output as JSON")]
        json: bool,
    },
    #[command(
        about = "Completely uninstall kasetto",
        long_about = "Remove all installed assets, $XDG_CONFIG_HOME/kasetto/, $XDG_DATA_HOME/kasetto/, and the kasetto binary itself.",
        after_help = crate::cli_examples!("kst self uninstall", "kst self uninstall --yes",)
    )]
    Uninstall {
        #[arg(long)]
        #[arg(help = "skip confirmation prompt")]
        yes: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_sync(args: &[&str]) -> SyncArgs {
        let cli = Cli::try_parse_from(args).expect("parse");
        match cli.command {
            Some(Commands::Sync { sync }) => sync,
            _ => panic!("expected sync command"),
        }
    }

    #[test]
    fn config_repeats_and_takes_several_paths_after_one_flag() {
        let repeated = parse_sync(&[
            "kasetto", "sync", "--config", "a.yaml", "--config", "b.yaml",
        ]);
        assert_eq!(repeated.config, vec!["a.yaml", "b.yaml"]);
        let globbed = parse_sync(&[
            "kasetto",
            "sync",
            "--config",
            "a.yaml",
            "b.yaml",
            "--dry-run",
        ]);
        assert_eq!(globbed.config, vec!["a.yaml", "b.yaml"]);
        assert!(globbed.dry_run);
        assert!(parse_sync(&["kasetto", "sync"]).config.is_empty());
    }

    #[test]
    fn update_absent_is_inactive() {
        let sync = parse_sync(&["kasetto", "sync"]);
        assert!(!sync.update_active());
        assert!(sync.update_only().is_empty());
    }

    #[test]
    fn update_flag_alone_is_active_with_no_names() {
        let sync = parse_sync(&["kasetto", "sync", "--update"]);
        assert!(sync.update_active());
        assert!(sync.update_only().is_empty());
    }

    #[test]
    fn update_with_names_is_active_and_selective() {
        let sync = parse_sync(&["kasetto", "sync", "--update", "foo", "bar"]);
        assert!(sync.update_active());
        assert_eq!(
            sync.update_only(),
            vec!["foo".to_string(), "bar".to_string()]
        );
    }

    #[test]
    fn update_local_alone_does_not_activate_update() {
        let sync = parse_sync(&["kasetto", "sync", "--update-local"]);
        assert!(sync.update_local);
        assert!(!sync.update_active());
        assert!(sync.update_only().is_empty());
    }

    #[test]
    fn update_local_combines_with_named_update() {
        let sync = parse_sync(&["kasetto", "sync", "--update-local", "--update", "foo"]);
        assert!(sync.update_local);
        assert!(sync.update_active());
        assert_eq!(sync.update_only(), vec!["foo".to_string()]);
    }

    #[test]
    fn frozen_aliases_locked() {
        let sync = parse_sync(&["kasetto", "sync", "--frozen"]);
        assert!(sync.locked);
    }
}
