//! Module that contains the supported agent registry and its per-asset destinations and formats.

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::{
    AgentFormat, AgentTarget, CommandFormat, CommandTarget, InstructionFormat, InstructionTarget,
    McpSettingsFormat, McpSettingsTarget, PluginTarget,
};

#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
#[serde(untagged)]
pub(crate) enum AgentField {
    One(Agent),
    Many(Vec<Agent>),
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Agent {
    #[serde(rename = "amp")]
    Amp,
    #[serde(rename = "antigravity")]
    Antigravity,
    #[serde(rename = "augment")]
    Augment,
    #[serde(rename = "claude-code")]
    ClaudeCode,
    #[serde(rename = "cline")]
    Cline,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "continue")]
    Continue,
    #[serde(rename = "cursor")]
    Cursor,
    #[serde(rename = "gemini-cli")]
    GeminiCli,
    #[serde(rename = "github-copilot")]
    GithubCopilot,
    #[serde(rename = "goose")]
    Goose,
    #[serde(rename = "grok")]
    Grok,
    #[serde(rename = "junie")]
    Junie,
    #[serde(rename = "kiro-cli")]
    KiroCli,
    #[serde(rename = "openclaw")]
    OpenClaw,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "openhands")]
    OpenHands,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "replit")]
    Replit,
    #[serde(rename = "roo")]
    Roo,
    #[serde(rename = "trae")]
    Trae,
    #[serde(rename = "warp")]
    Warp,
    #[serde(rename = "windsurf")]
    Windsurf,
    #[serde(rename = "zcode")]
    ZCode,
}

/// Every preset value (for clean / enumerating native MCP paths).
pub(crate) const AGENT_PRESETS: &[Agent] = &[
    Agent::Amp,
    Agent::Antigravity,
    Agent::Augment,
    Agent::ClaudeCode,
    Agent::Cline,
    Agent::Codex,
    Agent::Continue,
    Agent::Cursor,
    Agent::GeminiCli,
    Agent::GithubCopilot,
    Agent::Goose,
    Agent::Grok,
    Agent::Junie,
    Agent::KiroCli,
    Agent::OpenClaw,
    Agent::OpenCode,
    Agent::OpenHands,
    Agent::Pi,
    Agent::Replit,
    Agent::Roo,
    Agent::Trae,
    Agent::Warp,
    Agent::Windsurf,
    Agent::ZCode,
];

/// Deduped native MCP config files for every known MCP-capable agent.
pub(crate) fn all_mcp_settings_targets(
    home: &Path,
    kasetto_config: &Path,
) -> Vec<McpSettingsTarget> {
    dedup_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.mcp_settings_target(home, kasetto_config)),
    )
}

/// Deduped project MCP config files for every known MCP-capable agent.
pub(crate) fn all_mcp_project_targets(project_root: &Path) -> Vec<McpSettingsTarget> {
    dedup_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.mcp_project_target(project_root)),
    )
}

/// Deduplicate `iter` by the `Path` each item maps to via `key`, returning the
/// survivors sorted by that path (first occurrence wins).
fn dedup_by_path<T>(iter: impl Iterator<Item = T>, key: impl Fn(&T) -> &Path) -> Vec<T> {
    let mut seen = std::collections::HashSet::<PathBuf>::new();
    let mut out: Vec<T> = iter.filter(|t| seen.insert(key(t).to_path_buf())).collect();
    out.sort_by(|x, y| key(x).cmp(key(y)));
    out
}

fn dedup_targets(iter: impl Iterator<Item = Option<McpSettingsTarget>>) -> Vec<McpSettingsTarget> {
    dedup_by_path(iter.flatten(), |t| t.path.as_path())
}

fn dedup_command_targets(iter: impl Iterator<Item = Option<CommandTarget>>) -> Vec<CommandTarget> {
    dedup_by_path(iter.flatten(), |t| t.path.as_path())
}

/// Deduped global command directories for every known agent.
pub(crate) fn all_command_global_targets(home: &Path) -> Vec<CommandTarget> {
    dedup_command_targets(AGENT_PRESETS.iter().map(|a| a.commands_global_path(home)))
}

/// Deduped project-level command directories for every known agent.
pub(crate) fn all_command_project_targets(project_root: &Path) -> Vec<CommandTarget> {
    dedup_command_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.commands_project_path(project_root)),
    )
}

/// Deduped global command directories for a specific set of agents. Used by
/// `doctor` to scope the COMMAND DIRECTORIES panel to what the config wires.
pub(crate) fn command_global_targets(home: &Path, agents: &[Agent]) -> Vec<CommandTarget> {
    dedup_command_targets(agents.iter().map(|a| a.commands_global_path(home)))
}

/// Deduped project command directories for a specific set of agents.
pub(crate) fn command_project_targets(project_root: &Path, agents: &[Agent]) -> Vec<CommandTarget> {
    dedup_command_targets(agents.iter().map(|a| a.commands_project_path(project_root)))
}

fn dedup_agent_targets(iter: impl Iterator<Item = Option<AgentTarget>>) -> Vec<AgentTarget> {
    dedup_by_path(iter.flatten(), |t| t.path.as_path())
}

/// Deduped global subagent directories for every known agent.
pub(crate) fn all_agent_global_targets(home: &Path) -> Vec<AgentTarget> {
    dedup_agent_targets(AGENT_PRESETS.iter().map(|a| a.agents_global_path(home)))
}

/// Deduped project-level subagent directories for every known agent.
pub(crate) fn all_agent_project_targets(project_root: &Path) -> Vec<AgentTarget> {
    dedup_agent_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.agents_project_path(project_root)),
    )
}

/// Deduped global subagent directories for a specific set of agents.
pub(crate) fn agent_global_targets(home: &Path, agents: &[Agent]) -> Vec<AgentTarget> {
    dedup_agent_targets(agents.iter().map(|a| a.agents_global_path(home)))
}

/// Deduped project subagent directories for a specific set of agents.
pub(crate) fn agent_project_targets(project_root: &Path, agents: &[Agent]) -> Vec<AgentTarget> {
    dedup_agent_targets(agents.iter().map(|a| a.agents_project_path(project_root)))
}

fn dedup_paths(iter: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    dedup_by_path(iter, |p| p.as_path())
}

fn dedup_instruction_targets(
    iter: impl Iterator<Item = Option<InstructionTarget>>,
) -> Vec<InstructionTarget> {
    dedup_by_path(iter.flatten(), |t| t.path.as_path())
}

/// Deduped skill install directories for a specific set of agents. `doctor`
/// scans these for untracked skills.
pub(crate) fn skill_global_targets(home: &Path, agents: &[Agent]) -> Vec<PathBuf> {
    dedup_paths(agents.iter().map(|a| a.global_path(home)))
}

/// Deduped project-level skill install directories for a specific set of agents.
pub(crate) fn skill_project_targets(project_root: &Path, agents: &[Agent]) -> Vec<PathBuf> {
    dedup_paths(agents.iter().map(|a| a.project_path(project_root)))
}

/// Deduped global skill directories for every known agent.
pub(crate) fn all_skill_global_targets(home: &Path) -> Vec<PathBuf> {
    dedup_paths(AGENT_PRESETS.iter().map(|a| a.global_path(home)))
}

/// Deduped project-level skill directories for every known agent.
pub(crate) fn all_skill_project_targets(project_root: &Path) -> Vec<PathBuf> {
    dedup_paths(AGENT_PRESETS.iter().map(|a| a.project_path(project_root)))
}

/// Deduped global instruction targets (aggregate files + per-instruction dirs)
/// for a specific set of agents.
pub(crate) fn instruction_global_targets(home: &Path, agents: &[Agent]) -> Vec<InstructionTarget> {
    dedup_instruction_targets(agents.iter().map(|a| a.instructions_global_path(home)))
}

/// Deduped project-level instruction targets for a specific set of agents.
pub(crate) fn instruction_project_targets(
    project_root: &Path,
    agents: &[Agent],
) -> Vec<InstructionTarget> {
    dedup_instruction_targets(
        agents
            .iter()
            .map(|a| a.instructions_project_path(project_root)),
    )
}

/// Deduped global instruction targets for every known agent.
pub(crate) fn all_instruction_global_targets(home: &Path) -> Vec<InstructionTarget> {
    dedup_instruction_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.instructions_global_path(home)),
    )
}

/// Deduped project-level instruction targets for every known agent.
pub(crate) fn all_instruction_project_targets(project_root: &Path) -> Vec<InstructionTarget> {
    dedup_instruction_targets(
        AGENT_PRESETS
            .iter()
            .map(|a| a.instructions_project_path(project_root)),
    )
}

/// Deduped global MCP settings files for the MCP-capable agents in a set.
pub(crate) fn mcp_settings_targets(home: &Path, agents: &[Agent]) -> Vec<McpSettingsTarget> {
    dedup_targets(
        agents
            .iter()
            .map(|a| a.mcp_settings_target(home, Path::new(""))),
    )
}

/// Deduped project MCP settings files for the MCP-capable agents in a set.
pub(crate) fn mcp_settings_project_targets(
    project_root: &Path,
    agents: &[Agent],
) -> Vec<McpSettingsTarget> {
    dedup_targets(agents.iter().map(|a| a.mcp_project_target(project_root)))
}

#[inline]
fn cmd(base: &Path, rel: &str, format: CommandFormat) -> Option<CommandTarget> {
    Some(CommandTarget {
        path: base.join(rel),
        format,
    })
}

#[inline]
fn subagent(base: &Path, rel: &str, format: AgentFormat) -> Option<AgentTarget> {
    Some(AgentTarget {
        path: base.join(rel),
        format,
    })
}

#[inline]
fn instruction(base: &Path, rel: &str, format: InstructionFormat) -> Option<InstructionTarget> {
    Some(InstructionTarget {
        path: base.join(rel),
        format,
    })
}

/// Pi's user resources share a configurable root. Keep Kasetto aligned with
/// Pi's `PI_CODING_AGENT_DIR` handling, including leading-tilde expansion.
fn pi_agent_dir(home: &Path) -> PathBuf {
    pi_agent_dir_from(home, std::env::var_os("PI_CODING_AGENT_DIR").as_deref())
}

fn pi_agent_dir_from(home: &Path, configured: Option<&OsStr>) -> PathBuf {
    let Some(configured) = configured.filter(|value| !value.is_empty()) else {
        return home.join(".pi/agent");
    };
    let configured = Path::new(configured);
    if configured == Path::new("~") {
        return home.to_path_buf();
    }
    match configured.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => configured.to_path_buf(),
    }
}

/// VS Code / Copilot user-profile `mcp.json` (not Insiders).
fn vscode_user_mcp_json(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Code/User/mcp.json")
    } else if cfg!(target_os = "windows") {
        let base = std::env::var("APPDATA").unwrap_or_default();
        PathBuf::from(base).join("Code/User/mcp.json")
    } else {
        home.join(".config/Code/User/mcp.json")
    }
}

#[inline]
fn mcp_servers_target(base: &Path, rel: &str) -> McpSettingsTarget {
    McpSettingsTarget {
        path: base.join(rel),
        format: McpSettingsFormat::McpServers,
    }
}

pub(crate) fn grok_mcp_target(root: &Path) -> McpSettingsTarget {
    McpSettingsTarget {
        path: root.join(".grok/config.toml"),
        format: McpSettingsFormat::GrokToml,
    }
}

impl Agent {
    pub(crate) fn global_path(self, home: &Path) -> PathBuf {
        match self {
            Agent::Amp | Agent::Replit => home.join(".config/agents/skills"),
            Agent::Antigravity => home.join(".gemini/antigravity/skills"),
            Agent::Augment => home.join(".augment/skills"),
            Agent::ClaudeCode => home.join(".claude/skills"),
            // Codex scans `$HOME/.agents/skills`, never `.codex/skills`; the
            // latter holds only its config.toml and prompts (issue #48)
            Agent::Cline | Agent::Codex | Agent::Warp => home.join(".agents/skills"),
            Agent::Continue => home.join(".continue/skills"),
            Agent::Cursor => home.join(".cursor/skills"),
            Agent::GeminiCli => home.join(".gemini/skills"),
            Agent::GithubCopilot => home.join(".copilot/skills"),
            Agent::Goose => home.join(".config/goose/skills"),
            Agent::Grok => home.join(".grok/skills"),
            Agent::Junie => home.join(".junie/skills"),
            Agent::KiroCli => home.join(".kiro/skills"),
            Agent::OpenClaw => home.join(".openclaw/skills"),
            Agent::OpenCode => home.join(".config/opencode/skills"),
            Agent::OpenHands => home.join(".openhands/skills"),
            Agent::Pi => pi_agent_dir(home).join("skills"),
            Agent::Roo => home.join(".roo/skills"),
            Agent::Trae => home.join(".trae/skills"),
            Agent::Windsurf => home.join(".codeium/windsurf/skills"),
            Agent::ZCode => home.join(".zcode/skills"),
        }
    }

    /// Native MCP config location and merge format, if the agent supports MCP.
    pub(crate) fn mcp_settings_target(
        self,
        home: &Path,
        _kasetto_config: &Path,
    ) -> Option<McpSettingsTarget> {
        Some(match self {
            Agent::ClaudeCode => mcp_servers_target(home, ".claude.json"),
            Agent::Cursor => mcp_servers_target(home, ".cursor/mcp.json"),
            Agent::GithubCopilot => McpSettingsTarget {
                path: vscode_user_mcp_json(home),
                format: McpSettingsFormat::VsCodeServers,
            },
            Agent::GeminiCli => mcp_servers_target(home, ".gemini/settings.json"),
            Agent::Roo => mcp_servers_target(home, ".roo/mcp_settings.json"),
            Agent::Windsurf => mcp_servers_target(home, ".codeium/windsurf/mcp_config.json"),
            Agent::Cline => {
                mcp_servers_target(home, ".cline/data/settings/cline_mcp_settings.json")
            }
            Agent::Continue => mcp_servers_target(home, ".continue/mcpServers/kasetto.json"),
            Agent::Amp | Agent::Replit => mcp_servers_target(home, ".config/agents/mcp.json"),
            Agent::Antigravity => mcp_servers_target(home, ".gemini/antigravity/mcp.json"),
            Agent::Augment => mcp_servers_target(home, ".augment/mcp.json"),
            Agent::Warp => mcp_servers_target(home, ".warp/mcp.json"),
            Agent::Codex => McpSettingsTarget {
                path: home.join(".codex/config.toml"),
                format: McpSettingsFormat::CodexToml,
            },
            Agent::Goose => mcp_servers_target(home, ".config/goose/mcp.json"),
            Agent::Grok => grok_mcp_target(home),
            Agent::Junie => mcp_servers_target(home, ".junie/mcp.json"),
            Agent::KiroCli => mcp_servers_target(home, ".kiro/mcp.json"),
            Agent::OpenClaw => mcp_servers_target(home, ".openclaw/mcp.json"),
            Agent::OpenCode => McpSettingsTarget {
                path: home.join(".config/opencode/opencode.json"),
                format: McpSettingsFormat::OpenCode,
            },
            Agent::OpenHands => mcp_servers_target(home, ".openhands/mcp.json"),
            // Pi reads the generic `mcpServers` shape from its agent root, which
            // honors `PI_CODING_AGENT_DIR` like its skills and prompts
            Agent::Pi => mcp_servers_target(&pi_agent_dir(home), "mcp.json"),
            Agent::Trae => mcp_servers_target(home, ".trae/mcp.json"),
            Agent::ZCode => McpSettingsTarget {
                path: home.join(".zcode/cli/config.json"),
                format: McpSettingsFormat::ZCode,
            },
        })
    }

    /// Project-local skills directory for this agent, relative to `project_root`.
    pub(crate) fn project_path(self, project_root: &Path) -> PathBuf {
        match self {
            Agent::Amp | Agent::Replit => project_root.join(".agents/skills"),
            Agent::Antigravity => project_root.join(".gemini/antigravity/skills"),
            Agent::Augment => project_root.join(".augment/skills"),
            Agent::ClaudeCode => project_root.join(".claude/skills"),
            Agent::Cline | Agent::Codex | Agent::Warp => project_root.join(".agents/skills"),
            Agent::Continue => project_root.join(".continue/skills"),
            Agent::Cursor => project_root.join(".cursor/skills"),
            Agent::GeminiCli => project_root.join(".gemini/skills"),
            Agent::GithubCopilot => project_root.join(".copilot/skills"),
            Agent::Goose => project_root.join(".goose/skills"),
            Agent::Grok => project_root.join(".grok/skills"),
            Agent::Junie => project_root.join(".junie/skills"),
            Agent::KiroCli => project_root.join(".kiro/skills"),
            Agent::OpenClaw => project_root.join(".openclaw/skills"),
            Agent::OpenCode => project_root.join(".opencode/skills"),
            Agent::OpenHands => project_root.join(".openhands/skills"),
            Agent::Pi => project_root.join(".pi/skills"),
            Agent::Roo => project_root.join(".roo/skills"),
            Agent::Trae => project_root.join(".trae/skills"),
            Agent::Windsurf => project_root.join(".windsurf/skills"),
            Agent::ZCode => project_root.join(".zcode/skills"),
        }
    }

    /// Project-local MCP config location and merge format, if the agent supports MCP.
    pub(crate) fn mcp_project_target(self, project_root: &Path) -> Option<McpSettingsTarget> {
        Some(match self {
            Agent::ClaudeCode => McpSettingsTarget {
                path: project_root.join(".mcp.json"),
                format: McpSettingsFormat::McpServers,
            },
            Agent::Cursor => mcp_servers_target(project_root, ".cursor/mcp.json"),
            Agent::GithubCopilot => McpSettingsTarget {
                path: project_root.join(".vscode/mcp.json"),
                format: McpSettingsFormat::VsCodeServers,
            },
            Agent::GeminiCli => mcp_servers_target(project_root, ".gemini/settings.json"),
            Agent::Roo => mcp_servers_target(project_root, ".roo/mcp.json"),
            Agent::Windsurf => mcp_servers_target(project_root, ".windsurf/mcp.json"),
            Agent::Cline => mcp_servers_target(project_root, ".cline_mcp_servers.json"),
            Agent::Continue => {
                mcp_servers_target(project_root, ".continue/mcpServers/kasetto.json")
            }
            Agent::Codex => McpSettingsTarget {
                path: project_root.join(".codex/config.toml"),
                format: McpSettingsFormat::CodexToml,
            },
            Agent::Amp => mcp_servers_target(project_root, ".amp/mcp.json"),
            Agent::Trae => mcp_servers_target(project_root, ".trae/mcp.json"),
            Agent::Grok => grok_mcp_target(project_root),
            Agent::Junie => mcp_servers_target(project_root, ".junie/mcp/mcp.json"),
            Agent::KiroCli => mcp_servers_target(project_root, ".kiro/settings/mcp.json"),
            Agent::OpenCode => McpSettingsTarget {
                path: project_root.join(".opencode/opencode.json"),
                format: McpSettingsFormat::OpenCode,
            },
            Agent::ZCode => McpSettingsTarget {
                path: project_root.join(".zcode/config.json"),
                format: McpSettingsFormat::ZCode,
            },
            Agent::Pi => mcp_servers_target(project_root, ".pi/mcp.json"),
            Agent::Antigravity
            | Agent::Augment
            | Agent::Goose
            | Agent::OpenClaw
            | Agent::OpenHands
            | Agent::Replit
            | Agent::Warp => mcp_servers_target(project_root, ".mcp.json"),
        })
    }

    /// Global commands directory and write format for this agent, if supported.
    pub(crate) fn commands_global_path(self, home: &Path) -> Option<CommandTarget> {
        match self {
            Agent::ClaudeCode => cmd(home, ".claude/commands", CommandFormat::MarkdownFrontmatter),
            Agent::Windsurf => cmd(
                home,
                ".codeium/windsurf/global_workflows",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::OpenCode => cmd(
                home,
                ".config/opencode/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Pi => cmd(
                &pi_agent_dir(home),
                "prompts",
                CommandFormat::MarkdownFlatFrontmatter,
            ),
            Agent::Continue => cmd(home, ".continue/prompts", CommandFormat::PromptFile),
            Agent::Amp => cmd(
                home,
                ".config/amp/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Augment => cmd(
                home,
                ".augment/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Roo => cmd(home, ".roo/commands", CommandFormat::MarkdownFrontmatter),
            Agent::Grok => cmd(
                home,
                ".grok/commands",
                CommandFormat::MarkdownFlatFrontmatter,
            ),
            Agent::Codex => cmd(home, ".codex/prompts", CommandFormat::MarkdownFrontmatter),
            Agent::GeminiCli => cmd(home, ".gemini/commands", CommandFormat::GeminiToml),
            Agent::ZCode => cmd(home, ".zcode/commands", CommandFormat::MarkdownFrontmatter),
            Agent::Cursor
            | Agent::Cline
            | Agent::GithubCopilot
            | Agent::Junie
            | Agent::OpenHands
            | Agent::Antigravity
            | Agent::Goose
            | Agent::KiroCli
            | Agent::OpenClaw
            | Agent::Replit
            | Agent::Trae
            | Agent::Warp => None,
        }
    }

    /// Project-local commands directory and write format for this agent, if supported.
    pub(crate) fn commands_project_path(self, project_root: &Path) -> Option<CommandTarget> {
        match self {
            Agent::ClaudeCode => cmd(
                project_root,
                ".claude/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Cursor => cmd(
                project_root,
                ".cursor/commands",
                CommandFormat::MarkdownPlain,
            ),
            Agent::Windsurf => cmd(
                project_root,
                ".windsurf/workflows",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Cline => cmd(
                project_root,
                ".clinerules/workflows",
                CommandFormat::MarkdownPlain,
            ),
            Agent::OpenCode => cmd(
                project_root,
                ".opencode/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Pi => cmd(
                project_root,
                ".pi/prompts",
                CommandFormat::MarkdownFlatFrontmatter,
            ),
            Agent::Grok => cmd(
                project_root,
                ".grok/commands",
                CommandFormat::MarkdownFlatFrontmatter,
            ),
            Agent::Continue => cmd(project_root, ".continue/prompts", CommandFormat::PromptFile),
            Agent::GithubCopilot => cmd(project_root, ".github/prompts", CommandFormat::PromptMd),
            Agent::Amp => cmd(
                project_root,
                ".agents/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Augment => cmd(
                project_root,
                ".augment/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Roo => cmd(
                project_root,
                ".roo/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Junie => cmd(
                project_root,
                ".junie/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::OpenHands => cmd(
                project_root,
                ".openhands/microagents",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::GeminiCli => cmd(project_root, ".gemini/commands", CommandFormat::GeminiToml),
            Agent::ZCode => cmd(
                project_root,
                ".zcode/commands",
                CommandFormat::MarkdownFrontmatter,
            ),
            Agent::Antigravity
            | Agent::Codex
            | Agent::Goose
            | Agent::KiroCli
            | Agent::OpenClaw
            | Agent::Replit
            | Agent::Trae
            | Agent::Warp => None,
        }
    }

    /// Global subagent directory and write format for this agent, if supported.
    ///
    /// `None` covers tools with no file-defined subagents (Amp needs TypeScript,
    /// Continue keeps them in `config.yaml`, OpenClaw in its gateway config, Pi only
    /// through extensions, Replit and Warp not at all, Roo Code is discontinued),
    /// plus two that do have them but are left out for now: Antigravity, whose
    /// `tools` default of `[]` has undocumented semantics, and Windsurf, whose
    /// subagents belong to Devin Desktop rather than Cascade.
    pub(crate) fn agents_global_path(self, home: &Path) -> Option<AgentTarget> {
        use AgentFormat as F;
        match self {
            Agent::ClaudeCode => subagent(home, ".claude/agents", F::ClaudeCode),
            Agent::Cursor => subagent(home, ".cursor/agents", F::Cursor),
            Agent::GithubCopilot => subagent(home, ".copilot/agents", F::Copilot),
            Agent::Codex => subagent(home, ".codex/agents", F::CodexToml),
            Agent::GeminiCli => subagent(home, ".gemini/agents", F::Gemini),
            Agent::OpenCode => subagent(home, ".config/opencode/agents", F::OpenCode),
            Agent::Augment => subagent(home, ".augment/agents", F::Augment),
            Agent::Cline => subagent(home, ".cline/agents", F::Cline),
            Agent::Grok => subagent(home, ".grok/agents", F::Grok),
            Agent::Goose => subagent(home, ".goose/agents", F::Goose),
            Agent::Junie => subagent(home, ".junie/agents", F::Junie),
            Agent::KiroCli => subagent(home, ".kiro/agents", F::Kiro),
            Agent::OpenHands => subagent(home, ".openhands/agents", F::OpenHands),
            // Unverified: Trae's subagent docs name `~/.trae-cn/agents` (the CN
            // edition's home), while every other Trae user asset lives under `~/.trae`
            Agent::Trae => subagent(home, ".trae/agents", F::Trae),
            Agent::ZCode => subagent(home, ".zcode/agents", F::ZCode),
            Agent::Amp
            | Agent::Antigravity
            | Agent::Continue
            | Agent::OpenClaw
            | Agent::Pi
            | Agent::Replit
            | Agent::Roo
            | Agent::Warp
            | Agent::Windsurf => None,
        }
    }

    /// Project-local subagent directory and write format for this agent, if supported.
    ///
    /// ZCode documents only user-level subagents, so it has no project target.
    pub(crate) fn agents_project_path(self, project_root: &Path) -> Option<AgentTarget> {
        use AgentFormat as F;
        match self {
            Agent::ClaudeCode => subagent(project_root, ".claude/agents", F::ClaudeCode),
            Agent::Cursor => subagent(project_root, ".cursor/agents", F::Cursor),
            Agent::GithubCopilot => subagent(project_root, ".github/agents", F::Copilot),
            Agent::Codex => subagent(project_root, ".codex/agents", F::CodexToml),
            Agent::GeminiCli => subagent(project_root, ".gemini/agents", F::Gemini),
            Agent::OpenCode => subagent(project_root, ".opencode/agents", F::OpenCode),
            Agent::Augment => subagent(project_root, ".augment/agents", F::Augment),
            Agent::Cline => subagent(project_root, ".cline/agents", F::Cline),
            Agent::Grok => subagent(project_root, ".grok/agents", F::Grok),
            Agent::Goose => subagent(project_root, ".goose/agents", F::Goose),
            Agent::Junie => subagent(project_root, ".junie/agents", F::Junie),
            Agent::KiroCli => subagent(project_root, ".kiro/agents", F::Kiro),
            Agent::OpenHands => subagent(project_root, ".openhands/agents", F::OpenHands),
            Agent::Trae => subagent(project_root, ".trae/agents", F::Trae),
            Agent::Amp
            | Agent::Antigravity
            | Agent::Continue
            | Agent::OpenClaw
            | Agent::Pi
            | Agent::Replit
            | Agent::Roo
            | Agent::Warp
            | Agent::Windsurf
            | Agent::ZCode => None,
        }
    }

    /// Global file that declares plugin marketplaces and enabled plugins: a
    /// settings file the tool installs from, or Codex's `config.toml`, which
    /// Kasetto fills through the `codex plugin` CLI.
    pub(crate) fn plugins_global_target(self, home: &Path) -> Option<PluginTarget> {
        match self {
            Agent::ClaudeCode => Some(PluginTarget::Settings {
                path: home.join(".claude/settings.json"),
            }),
            // Copilot CLI reads the same two keys and installs the plugin itself
            Agent::GithubCopilot => Some(PluginTarget::Settings {
                path: home.join(".copilot/settings.json"),
            }),
            // Codex writes only under `$CODEX_HOME`, so it has no project target
            Agent::Codex => Some(PluginTarget::Codex {
                config: crate::plugins::codex::codex_home(home).join("config.toml"),
            }),
            Agent::Grok => Some(PluginTarget::Grok {
                home: crate::plugins::grok::home(home),
            }),
            _ => None,
        }
    }

    /// Project settings file that declares plugin marketplaces and enabled plugins.
    /// Claude Code applies it only after the folder is trusted, and fetches an
    /// external-source plugin from it only once each user installs it.
    pub(crate) fn plugins_project_target(self, project_root: &Path) -> Option<PluginTarget> {
        match self {
            Agent::ClaudeCode => Some(PluginTarget::Settings {
                path: project_root.join(".claude/settings.json"),
            }),
            Agent::GithubCopilot => Some(PluginTarget::Settings {
                path: project_root.join(".github/copilot/settings.json"),
            }),
            _ => None,
        }
    }

    /// Project-local instructions destination and write format for this agent.
    ///
    /// Project paths are verified against each agent's official docs (early
    /// 2026). Aggregate formats are single shared instruction files; dir formats
    /// hold one file per instruction. `OpenClaw` has no project-scoped instructions concept
    /// (its `AGENTS.md` lives in the machine-level workspace; see
    /// `instructions_global_path`).
    pub(crate) fn instructions_project_path(
        self,
        project_root: &Path,
    ) -> Option<InstructionTarget> {
        use InstructionFormat::{AggregateMarkdown as Agg, CursorMdc, PlainMarkdownDir as Dir};
        match self {
            // Aggregate single-file instruction files
            Agent::ClaudeCode => instruction(project_root, "CLAUDE.md", Agg),
            Agent::Codex | Agent::Grok => instruction(project_root, "AGENTS.md", Agg),
            Agent::OpenCode => instruction(project_root, "AGENTS.md", Agg),
            Agent::Amp => instruction(project_root, "AGENTS.md", Agg),
            Agent::Pi => instruction(project_root, "AGENTS.md", Agg),
            // Antigravity's native file is GEMINI.md (takes precedence over AGENTS.md)
            Agent::Antigravity => instruction(project_root, "GEMINI.md", Agg),
            Agent::GeminiCli => instruction(project_root, "GEMINI.md", Agg),
            Agent::GithubCopilot => {
                instruction(project_root, ".github/copilot-instructions.md", Agg)
            }
            // Junie's current primary file is .junie/AGENTS.md (.junie/guidelines.md is legacy)
            Agent::Junie => instruction(project_root, ".junie/AGENTS.md", Agg),
            Agent::Goose => instruction(project_root, ".goosehints", Agg),
            Agent::Warp => instruction(project_root, "WARP.md", Agg),
            // Replit Agent reads replit.md, not AGENTS.md
            Agent::Replit => instruction(project_root, "replit.md", Agg),
            // OpenHands' always-on repo instructions live in this single file
            Agent::OpenHands => instruction(project_root, ".openhands/microagents/repo.md", Agg),
            // ZCode reads the workspace AGENTS.md after the user-global one
            Agent::ZCode => instruction(project_root, "AGENTS.md", Agg),
            // Cursor MDC: per-instruction files with reconstructed frontmatter
            Agent::Cursor => instruction(project_root, ".cursor/rules", CursorMdc),
            // Per-instruction plain-markdown directories
            Agent::Windsurf => instruction(project_root, ".windsurf/rules", Dir),
            Agent::Cline => instruction(project_root, ".clinerules", Dir),
            Agent::Continue => instruction(project_root, ".continue/rules", Dir),
            Agent::Roo => instruction(project_root, ".roo/rules", Dir),
            Agent::Augment => instruction(project_root, ".augment/rules", Dir),
            Agent::KiroCli => instruction(project_root, ".kiro/steering", Dir),
            Agent::Trae => instruction(project_root, ".trae/rules", Dir),
            // OpenClaw has no per-project instructions file (workspace-level only)
            Agent::OpenClaw => None,
        }
    }

    /// Global / user-level instructions destination for this agent.
    ///
    /// Most are documented official paths; a few are community-reported and not
    /// yet in official docs (notably Cursor `~/.cursor/rules`, Cline
    /// `~/Documents/Cline/Rules`), harmless where a given build ignores them.
    /// Returns `None` for agents whose global instructions are UI-managed (Warp, Trae)
    /// or have no documented on-disk location (Continue, OpenHands, Replit).
    pub(crate) fn instructions_global_path(self, home: &Path) -> Option<InstructionTarget> {
        use InstructionFormat::{AggregateMarkdown as Agg, CursorMdc, PlainMarkdownDir as Dir};
        match self {
            Agent::ClaudeCode => instruction(home, ".claude/CLAUDE.md", Agg),
            Agent::Grok => instruction(home, ".grok/AGENTS.md", Agg),
            Agent::Codex => instruction(home, ".codex/AGENTS.md", Agg),
            Agent::GeminiCli => instruction(home, ".gemini/GEMINI.md", Agg),
            Agent::Antigravity => instruction(home, ".gemini/GEMINI.md", Agg),
            Agent::Junie => instruction(home, ".junie/AGENTS.md", Agg),
            Agent::OpenCode => instruction(home, ".config/opencode/AGENTS.md", Agg),
            Agent::Amp => instruction(home, ".config/amp/AGENTS.md", Agg),
            Agent::Pi => instruction(&pi_agent_dir(home), "AGENTS.md", Agg),
            Agent::Goose => instruction(home, ".config/goose/.goosehints", Agg),
            Agent::GithubCopilot => instruction(home, ".copilot/copilot-instructions.md", Agg),
            Agent::OpenClaw => instruction(home, ".openclaw/workspace/AGENTS.md", Agg),
            Agent::ZCode => instruction(home, ".zcode/AGENTS.md", Agg),
            Agent::Windsurf => instruction(home, ".codeium/windsurf/memories/global_rules.md", Agg),
            Agent::KiroCli => instruction(home, ".kiro/steering", Dir),
            Agent::Augment => instruction(home, ".augment/rules", Dir),
            Agent::Roo => instruction(home, ".roo/rules", Dir),
            Agent::Cline => instruction(home, "Documents/Cline/Rules", Dir),
            // Community-supported (not yet in official docs): global ~/.cursor/rules
            // is read as .mdc by recent Cursor builds; harmless where it isn't
            Agent::Cursor => instruction(home, ".cursor/rules", CursorMdc),
            // UI-managed or no documented on-disk global instructions
            Agent::Warp | Agent::Trae | Agent::Continue | Agent::OpenHands | Agent::Replit => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_global_path_known_agents() {
        let home = Path::new("/tmp/home");
        assert_eq!(
            Agent::ClaudeCode.commands_global_path(home).unwrap().path,
            home.join(".claude/commands")
        );
        assert_eq!(
            Agent::Windsurf.commands_global_path(home).unwrap().path,
            home.join(".codeium/windsurf/global_workflows")
        );
        assert_eq!(
            Agent::GeminiCli.commands_global_path(home).unwrap().format,
            CommandFormat::GeminiToml
        );
        assert!(Agent::Cursor.commands_global_path(home).is_none());
        assert!(Agent::Trae.commands_global_path(home).is_none());
    }

    #[test]
    fn commands_project_path_known_agents() {
        let pr = Path::new("/work");
        assert_eq!(
            Agent::Cursor.commands_project_path(pr).unwrap().path,
            pr.join(".cursor/commands")
        );
        assert_eq!(
            Agent::Cursor.commands_project_path(pr).unwrap().format,
            CommandFormat::MarkdownPlain
        );
        assert_eq!(
            Agent::GithubCopilot
                .commands_project_path(pr)
                .unwrap()
                .format,
            CommandFormat::PromptMd
        );
        assert!(Agent::Codex.commands_project_path(pr).is_none());
        assert!(Agent::Warp.commands_project_path(pr).is_none());
    }

    #[test]
    fn instructions_project_path_known_agents() {
        let pr = Path::new("/work");
        assert_eq!(
            Agent::ClaudeCode
                .instructions_project_path(pr)
                .unwrap()
                .path,
            pr.join("CLAUDE.md")
        );
        assert!(
            Agent::ClaudeCode
                .instructions_project_path(pr)
                .unwrap()
                .format
                .is_aggregate()
        );
        assert_eq!(
            Agent::Cursor.instructions_project_path(pr).unwrap().format,
            InstructionFormat::CursorMdc
        );
        assert_eq!(
            Agent::Windsurf
                .instructions_project_path(pr)
                .unwrap()
                .format,
            InstructionFormat::PlainMarkdownDir
        );
        assert_eq!(
            Agent::Codex.instructions_project_path(pr).unwrap().path,
            pr.join("AGENTS.md")
        );
        // Doc-verified corrections
        assert_eq!(
            Agent::Replit.instructions_project_path(pr).unwrap().path,
            pr.join("replit.md")
        );
        assert_eq!(
            Agent::Antigravity
                .instructions_project_path(pr)
                .unwrap()
                .path,
            pr.join("GEMINI.md")
        );
        assert_eq!(
            Agent::OpenHands.instructions_project_path(pr).unwrap().path,
            pr.join(".openhands/microagents/repo.md")
        );
        assert_eq!(
            Agent::Junie.instructions_project_path(pr).unwrap().path,
            pr.join(".junie/AGENTS.md")
        );
        // OpenClaw has no per-project instructions concept
        assert!(Agent::OpenClaw.instructions_project_path(pr).is_none());
        // Every other preset resolves to a project instructions target
        for a in AGENT_PRESETS.iter().filter(|a| **a != Agent::OpenClaw) {
            assert!(
                a.instructions_project_path(pr).is_some(),
                "{a:?} missing project instructions"
            );
        }
    }

    #[test]
    fn instructions_global_path_for_agents_with_global_location() {
        let home = Path::new("/tmp/home");
        assert_eq!(
            Agent::ClaudeCode
                .instructions_global_path(home)
                .unwrap()
                .path,
            home.join(".claude/CLAUDE.md")
        );
        assert_eq!(
            Agent::Junie.instructions_global_path(home).unwrap().path,
            home.join(".junie/AGENTS.md")
        );
        assert_eq!(
            Agent::OpenClaw.instructions_global_path(home).unwrap().path,
            home.join(".openclaw/workspace/AGENTS.md")
        );
        // Cursor global ~/.cursor/rules (community-supported .mdc dir)
        let cursor = Agent::Cursor.instructions_global_path(home).unwrap();
        assert_eq!(cursor.path, home.join(".cursor/rules"));
        assert_eq!(cursor.format, InstructionFormat::CursorMdc);
        // Warp / Trae globals are UI-managed → no syncable file
        assert!(Agent::Warp.instructions_global_path(home).is_none());
        assert!(Agent::Trae.instructions_global_path(home).is_none());
    }

    #[test]
    fn grok_resolves_native_destinations_in_both_scopes() {
        let home = Path::new("/home/user");
        let project = Path::new("/project");
        let agent: Agent = serde_yaml::from_str("grok").unwrap();
        assert_eq!(agent.global_path(home), home.join(".grok/skills"));
        assert_eq!(agent.project_path(project), project.join(".grok/skills"));
        for (root, command, subagent, mcp) in [
            (
                home,
                agent.commands_global_path(home),
                agent.agents_global_path(home),
                agent.mcp_settings_target(home, Path::new("")),
            ),
            (
                project,
                agent.commands_project_path(project),
                agent.agents_project_path(project),
                agent.mcp_project_target(project),
            ),
        ] {
            let command = command.unwrap();
            assert_eq!(command.path, root.join(".grok/commands"));
            assert_eq!(command.format, CommandFormat::MarkdownFlatFrontmatter);
            assert_eq!(subagent.unwrap().path, root.join(".grok/agents"));
            assert_eq!(mcp.unwrap(), grok_mcp_target(root));
        }
        assert_eq!(
            agent.instructions_global_path(home).unwrap().path,
            home.join(".grok/AGENTS.md")
        );
        assert_eq!(
            agent.instructions_project_path(project).unwrap().path,
            project.join("AGENTS.md")
        );
    }

    #[test]
    fn zcode_paths() {
        let home = Path::new("/tmp/home");
        let pr = Path::new("/work");
        assert_eq!(Agent::ZCode.global_path(home), home.join(".zcode/skills"));
        assert_eq!(Agent::ZCode.project_path(pr), pr.join(".zcode/skills"));
        assert_eq!(
            Agent::ZCode.commands_global_path(home).unwrap().path,
            home.join(".zcode/commands")
        );
        assert_eq!(
            Agent::ZCode.commands_project_path(pr).unwrap().format,
            CommandFormat::MarkdownFrontmatter
        );
        let mcp = Agent::ZCode
            .mcp_settings_target(home, Path::new(""))
            .unwrap();
        assert_eq!(mcp.path, home.join(".zcode/cli/config.json"));
        assert_eq!(mcp.format, McpSettingsFormat::ZCode);
        assert_eq!(
            Agent::ZCode.mcp_project_target(pr).unwrap().path,
            pr.join(".zcode/config.json")
        );
        assert_eq!(
            Agent::ZCode.instructions_global_path(home).unwrap().path,
            home.join(".zcode/AGENTS.md")
        );
        assert_eq!(
            Agent::ZCode.instructions_project_path(pr).unwrap().path,
            pr.join("AGENTS.md")
        );
    }

    #[test]
    fn pi_paths_and_formats() {
        let home = Path::new("/tmp/home");
        let pr = Path::new("/work");
        let global_root = pi_agent_dir(home);

        assert_eq!(Agent::Pi.global_path(home), global_root.join("skills"));
        assert_eq!(Agent::Pi.project_path(pr), pr.join(".pi/skills"));
        let global_command = Agent::Pi.commands_global_path(home).unwrap();
        assert_eq!(global_command.path, global_root.join("prompts"));
        assert_eq!(
            global_command.format,
            CommandFormat::MarkdownFlatFrontmatter
        );
        let project_command = Agent::Pi.commands_project_path(pr).unwrap();
        assert_eq!(project_command.path, pr.join(".pi/prompts"));
        assert_eq!(
            project_command.format,
            CommandFormat::MarkdownFlatFrontmatter
        );
        assert_eq!(
            Agent::Pi.instructions_global_path(home).unwrap().path,
            global_root.join("AGENTS.md")
        );
        assert_eq!(
            Agent::Pi.instructions_project_path(pr).unwrap().path,
            pr.join("AGENTS.md")
        );
        let global_mcp = Agent::Pi.mcp_settings_target(home, Path::new("")).unwrap();
        assert_eq!(global_mcp.path, global_root.join("mcp.json"));
        assert_eq!(global_mcp.format, McpSettingsFormat::McpServers);
        let project_mcp = Agent::Pi.mcp_project_target(pr).unwrap();
        assert_eq!(project_mcp.path, pr.join(".pi/mcp.json"));
        assert_eq!(project_mcp.format, McpSettingsFormat::McpServers);
        assert_eq!(serde_yaml::from_str::<Agent>("pi").unwrap(), Agent::Pi);
    }

    #[test]
    fn pi_agent_dir_honors_native_override_shape() {
        let home = Path::new("/tmp/home");
        assert_eq!(pi_agent_dir_from(home, None), home.join(".pi/agent"));
        assert_eq!(
            pi_agent_dir_from(home, Some(OsStr::new(""))),
            home.join(".pi/agent")
        );
        assert_eq!(
            pi_agent_dir_from(home, Some(OsStr::new("~/custom-pi"))),
            home.join("custom-pi")
        );
        assert_eq!(
            pi_agent_dir_from(home, Some(OsStr::new("relative-pi"))),
            PathBuf::from("relative-pi")
        );
    }

    #[test]
    fn all_command_global_targets_dedupes_and_sorts() {
        let home = Path::new("/tmp/home");
        let all = all_command_global_targets(home);
        assert!(!all.is_empty());
        for w in all.windows(2) {
            assert!(w[0].path <= w[1].path);
        }
    }

    #[test]
    fn all_skill_project_targets_dedupes_and_sorts() {
        let pr = Path::new("/work");
        let all = all_skill_project_targets(pr);
        assert!(!all.is_empty());
        // Amp/Cline/Warp/Replit all map to .agents/skills, must collapse to one
        assert_eq!(
            all.iter().filter(|p| p.ends_with(".agents/skills")).count(),
            1
        );
        for w in all.windows(2) {
            assert!(w[0] <= w[1]);
        }
    }

    #[test]
    fn all_instruction_global_targets_dedupes_and_sorts() {
        let home = Path::new("/tmp/home");
        let all = all_instruction_global_targets(home);
        assert!(!all.is_empty());
        for w in all.windows(2) {
            assert!(w[0].path <= w[1].path);
        }
    }
}
