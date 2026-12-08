//! Module that contains the `kasetto.lock` state schema and run report/summary types.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::Scope;
use crate::audit::{AssetKind, RiskLevel};

/// Schema version of `kasetto.lock`. Bumped to 2 for the portable format
/// (relative `destination` paths, no machine-/run-specific fields), then to 3
/// when the `instructions` asset kind joined skills/commands/MCPs, and to 4
/// for Grok MCP ownership.
pub(crate) const LOCK_VERSION: u8 = 4;

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub(crate) struct SkillEntry {
    /// Install path(s) relative to the scope root (portable across machines),
    /// comma-joined when more than one agent is configured so every agent dir
    /// the skill was written to is tracked. Legacy locks may store a single
    /// absolute path here, which is still honored.
    pub destination: String,
    pub hash: String,
    pub skill: String,
    #[serde(default)]
    pub description: String,
    pub source: String,
    pub source_revision: String,
    /// Scope this entry was installed under (present for locks written by newer kasetto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct State {
    pub version: u8,
    pub skills: BTreeMap<String, SkillEntry>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: LOCK_VERSION,
            skills: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Serialize, Default)]
pub(crate) struct Summary {
    pub installed: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub broken: usize,
    pub failed: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct Action {
    pub source: Option<String>,
    pub skill: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    pub run_id: String,
    pub config: String,
    pub destination: String,
    pub dry_run: bool,
    pub summary: Summary,
    pub actions: Vec<Action>,
    /// The security gate's result; `None` (serialized `null`) when the gate did
    /// not run, so a JSON consumer can tell "passed" from "never judged".
    pub audit: Option<AuditGate>,
    /// Non-fatal notes from the run, such as subagent fields a target format
    /// dropped. Omitted from JSON when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// What the `sync` security gate decided, carried in the report and the runtime
/// state. Holds only what a verdict already sanitises (kind, name, source,
/// level, provider), never a summary or anything from an MCP definition.
#[derive(Debug, Serialize)]
pub(crate) struct AuditGate {
    pub threshold: RiskLevel,
    pub fail_on_unverified: bool,
    /// Assets at or above the threshold, worst first.
    pub violations: Vec<AuditViolation>,
    /// Assets that could not be fully verified; they fail the gate only when
    /// `fail_on_unverified` is set.
    pub unverified: usize,
    pub passed: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct AuditViolation {
    pub kind: AssetKind,
    pub name: String,
    pub source: String,
    pub level: RiskLevel,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub(crate) struct InstalledSkill {
    pub id: String,
    pub scope: Scope,
    pub name: String,
    pub description: String,
    pub source: String,
    pub skill: String,
    pub destination: String,
    pub hash: String,
    pub source_revision: String,
    pub updated_at: String,
    pub updated_ago: String,
}

#[derive(Debug, Serialize, Clone)]
pub(crate) struct SyncFailure {
    pub name: String,
    pub source: String,
    pub reason: String,
}
