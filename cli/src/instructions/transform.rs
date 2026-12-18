//! Module that contains per-format instruction rendering and managed-block aggregate edits.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::frontmatter::Parsed;
use crate::model::{InstructionFormat, InstructionTarget};

/// Returns the on-disk relative filename for an instruction in a per-instruction directory
/// format. Namespaced names are flattened with `-`. Not used for aggregate
/// formats, where the destination is the shared file in `InstructionTarget.path`.
fn derive_relpath(name: &str, format: InstructionFormat) -> PathBuf {
    let flat = name.replace(':', "-");
    match format {
        InstructionFormat::CursorMdc => PathBuf::from(format!("{flat}.mdc")),
        InstructionFormat::PlainMarkdownDir => PathBuf::from(format!("{flat}.md")),
        // Aggregate formats have no per-instruction relpath; callers must not ask
        InstructionFormat::AggregateMarkdown => PathBuf::from(format!("{flat}.md")),
    }
}

/// Render the content an instruction contributes for the given format.
///
/// For dir formats this is the full file body. For aggregate formats this is
/// the block content that [`upsert_block`] wraps in managed markers.
pub(crate) fn render(parsed: &Parsed, format: InstructionFormat) -> String {
    match format {
        InstructionFormat::CursorMdc => render_cursor_mdc(parsed),
        // Body only, frontmatter stripped. globs/alwaysApply have no meaning
        // for agents that don't scope instructions, so they are dropped here
        InstructionFormat::PlainMarkdownDir | InstructionFormat::AggregateMarkdown => {
            parsed.body.clone()
        }
    }
}

/// Cursor MDC: reconstruct the `description` / `globs` / `alwaysApply`
/// frontmatter from whatever the source carried, then the body.
fn render_cursor_mdc(parsed: &Parsed) -> String {
    let meta = InstructionMeta::from(parsed.frontmatter.as_deref());
    let mut fm: Vec<String> = Vec::new();
    if let Some(d) = &meta.description {
        fm.push(format!("description: {d}"));
    }
    if let Some(g) = &meta.globs {
        fm.push(format!("globs: {g}"));
    }
    if let Some(a) = meta.always_apply {
        fm.push(format!("alwaysApply: {a}"));
    }
    if fm.is_empty() {
        return parsed.body.clone();
    }
    format!("---\n{}\n---\n{}", fm.join("\n"), parsed.body)
}

/// The Cursor-relevant fields extracted from an instruction's source frontmatter.
struct InstructionMeta {
    description: Option<String>,
    /// Stored as the rendered string (a CSV when the source used a list).
    globs: Option<String>,
    always_apply: Option<bool>,
}

impl InstructionMeta {
    fn from(frontmatter: Option<&str>) -> Self {
        let mut out = InstructionMeta {
            description: None,
            globs: None,
            always_apply: None,
        };
        let Some(fm) = frontmatter else { return out };
        let Ok(value) = serde_yaml::from_str::<serde_yaml::Value>(fm) else {
            return out;
        };
        out.description = value
            .get("description")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        out.always_apply = value.get("alwaysApply").and_then(|v| v.as_bool());
        out.globs = value.get("globs").and_then(globs_to_string);
        out
    }
}

/// Render a `globs` YAML value as a string Cursor accepts: a scalar passes
/// through; a sequence is joined into a comma-separated list.
fn globs_to_string(v: &serde_yaml::Value) -> Option<String> {
    match v {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Sequence(seq) => {
            let parts: Vec<String> = seq
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            }
        }
        _ => None,
    }
}

/// Stable, markdown-comment-safe identity for an instruction's managed block in a shared
/// file. Keyed on `(source, name)` so two sources contributing a same-named instruction
/// (e.g. `style`) get distinct blocks. Recomputable at removal time from the
/// lock entry's `source` + `name`.
pub(crate) fn block_id(source: &str, name: &str) -> String {
    let digest = crate::fsops::hash_str(&format!("{source}::{name}"));
    format!("{name}-{}", &digest[..8])
}

/// A top-level kasetto-managed block found in an aggregate file.
pub(crate) struct ScannedBlock {
    pub(crate) id: String,
    /// The bytes from the start of the START marker to the end of the END
    /// marker, or `None` when no END follows START, as a hand edit can leave.
    pub(crate) span: Option<Range<usize>>,
}

/// Every top-level `<!-- kasetto:instruction:<id> START -->` marker in `text`,
/// in file order. Used to find orphaned blocks (markers kasetto wrote whose id
/// the lock no longer tracks) without ever inspecting user-authored prose.
///
/// Only ids matching the shape [`block_id`] emits (`<name>-<8 lowercase hex>`)
/// count, and only a marker alone on its own line, as kasetto writes it.
/// Markers in inline code, in an indented code block or inside a fenced code
/// block are a user's example, not a block. The scan resumes after each block's END, so a marker or a fence
/// inside a block's body never counts or hides a later block.
pub(crate) fn scan_managed_blocks(text: &str) -> Vec<ScannedBlock> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut pos = 0;
    while pos < text.len() {
        let line_end = text[pos..].find('\n').map_or(text.len(), |n| pos + n + 1);
        let line = &text[pos..line_end];
        if let Some((ch, len)) = fence {
            if fence_run(line)
                .is_some_and(|(c, n, rest)| c == ch && n >= len && rest.trim().is_empty())
            {
                fence = None;
            }
            pos = line_end;
            continue;
        }
        if let Some((ch, len, _)) = fence_run(line) {
            fence = Some((ch, len));
            pos = line_end;
            continue;
        }
        if let Some((marker, id)) = start_marker(text, pos, line_end) {
            let (_, end) = markers(id);
            let Some(e) = find_marker_line(text, line_end, &end) else {
                out.push(ScannedBlock {
                    id: id.to_string(),
                    span: None,
                });
                pos = line_end;
                continue;
            };
            let block_end = e + end.len();
            out.push(ScannedBlock {
                id: id.to_string(),
                span: Some(marker..block_end),
            });
            pos = text[block_end..]
                .find('\n')
                .map_or(text.len(), |n| block_end + n + 1);
            continue;
        }
        pos = line_end;
    }
    out
}

/// The start offset and block id of the START marker on `text[pos..line_end]`,
/// when that line holds nothing else and is indented at most three spaces, as
/// kasetto writes it. A marker in inline code, after other text, or in an
/// indented code block is the user's prose and never a block.
fn start_marker(text: &str, pos: usize, line_end: usize) -> Option<(usize, &str)> {
    let (indent, marker) = marker_line(&text[pos..line_end])?;
    let id = marker
        .strip_prefix("<!-- kasetto:instruction:")?
        .strip_suffix(" START -->")?;
    looks_like_block_id(id).then_some((pos + indent, id))
}

/// The offset of the first line at or after `from` that holds exactly
/// `marker`, under the same rule as [`start_marker`].
fn find_marker_line(text: &str, mut from: usize, marker: &str) -> Option<usize> {
    while from < text.len() {
        let line_end = text[from..].find('\n').map_or(text.len(), |n| from + n + 1);
        if let Some((indent, found)) = marker_line(&text[from..line_end])
            && found == marker
        {
            return Some(from + indent);
        }
        from = line_end;
    }
    None
}

/// The indent and trimmed text of `line` when it is indented at most three
/// spaces; four or more make it an indented code block.
fn marker_line(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    (indent <= 3).then_some((indent, trimmed.trim_end()))
}

/// The id of every complete top-level block [`scan_managed_blocks`] finds.
#[cfg(test)]
pub(crate) fn scan_managed_block_ids(text: &str) -> Vec<String> {
    scan_managed_blocks(text)
        .into_iter()
        .filter(|b| b.span.is_some())
        .map(|b| b.id)
        .collect()
}

/// The fence character, run length and rest of `line` when it opens or
/// closes a CommonMark fenced code block: up to three spaces, then three or
/// more backticks or tildes.
fn fence_run(line: &str) -> Option<(u8, usize, &str)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let ch = *trimmed.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == ch).count();
    (len >= 3).then(|| (ch, len, &trimmed[len..]))
}

/// Whether `id` has the `<name>-<8 lowercase hex>` shape produced by [`block_id`].
fn looks_like_block_id(id: &str) -> bool {
    let Some((name, suffix)) = id.rsplit_once('-') else {
        return false;
    };
    !name.is_empty()
        && suffix.len() == 8
        && suffix
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn markers(id: &str) -> (String, String) {
    (
        format!("<!-- kasetto:instruction:{id} START -->"),
        format!("<!-- kasetto:instruction:{id} END -->"),
    )
}

/// The line under a block's START marker naming the hash of the source file the
/// block was rendered from, the same hash the lock records for the instruction.
/// It is what lets a sync that does not re-read the source tell a block written
/// from another version of it. A line of its own rather than part of START, so
/// a kasetto that predates it still finds and replaces the block.
fn source_line(id: &str, source_hash: &str) -> String {
    format!("<!-- kasetto:instruction:{id} source-sha256:{source_hash} -->")
}

/// Locate the managed block: the first `start` marker, then the first `end`
/// marker that follows it. Returns `(block_start, block_end_exclusive)`.
///
/// Scoping the END search to *after* START is what keeps this correct. A naive
/// independent `find(end)` would match an earlier block's END (or a stray END in
/// someone's prose) and slice the wrong region. Combined with the content-hashed
/// block id, a collision with a marker embedded in an instruction body is implausible.
fn find_block(existing: &str, start: &str, end: &str) -> Option<(usize, usize)> {
    let s = existing.find(start)?;
    let after_start = s + start.len();
    let e = existing[after_start..].find(end)? + after_start;
    Some((s, e + end.len()))
}

/// Strip a single leading newline (LF or CRLF) so a replaced block doesn't
/// accrete blank lines, tolerant of CRLF files (e.g. a Windows-saved CLAUDE.md).
fn strip_leading_newline(s: &str) -> &str {
    s.strip_prefix("\r\n")
        .or_else(|| s.strip_prefix('\n'))
        .unwrap_or(s)
}

/// Insert or replace the managed block for `id` in `existing`, preserving every
/// byte outside the block (user content and other instructions' blocks).
/// `source_hash` is the hash of the source file `content` was rendered from.
pub(crate) fn upsert_block(existing: &str, id: &str, source_hash: &str, content: &str) -> String {
    let (start, end) = markers(id);
    let source = source_line(id, source_hash);
    let body = content.trim_matches('\n');
    let block = format!("{start}\n{source}\n{body}\n{end}\n");

    if let Some((s, region_end)) = find_block(existing, &start, &end) {
        let mut out = String::with_capacity(existing.len());
        out.push_str(&existing[..s]);
        out.push_str(&block);
        out.push_str(strip_leading_newline(&existing[region_end..]));
        return out;
    }

    let mut out = existing.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&block);
    out
}

/// The source hash recorded in the managed block for `id` in `text`, or `None`
/// when there is no such block or it was written before blocks carried one.
pub(crate) fn block_source_hash<'a>(text: &'a str, id: &str) -> Option<&'a str> {
    let (start, end) = markers(id);
    let (s, _) = find_block(text, &start, &end)?;
    let first = strip_leading_newline(&text[s + start.len()..]);
    let prefix = format!("<!-- kasetto:instruction:{id} source-sha256:");
    let rest = first.strip_prefix(&prefix)?;
    let (hash, _) = rest.split_once(" -->")?;
    Some(hash)
}

/// Remove the managed block for `id` from `existing`, collapsing the surrounding
/// blank lines so the rest of the file stays tidy. A no-op when the block is
/// absent.
pub(crate) fn remove_block(existing: &str, id: &str) -> String {
    let (start, end) = markers(id);
    match find_block(existing, &start, &end) {
        Some((s, region_end)) => remove_span(existing, s..region_end),
        None => existing.to_string(),
    }
}

/// Remove the bytes in `span` from `existing`, collapsing the blank lines
/// around it the way [`remove_block`] does.
pub(crate) fn remove_span(existing: &str, span: Range<usize>) -> String {
    let (s, region_end) = (span.start, span.end);
    let before = existing[..s].trim_end_matches(['\r', '\n']);
    let after = existing[region_end..].trim_start_matches(['\r', '\n']);
    match (before.is_empty(), after.is_empty()) {
        (true, true) => String::new(),
        (true, false) => after.to_string(),
        (false, true) => format!("{before}\n"),
        (false, false) => format!("{before}\n\n{after}"),
    }
}

/// Absolute path an instruction is written to for the given target. For aggregate
/// formats this is the shared file; for dir formats it joins the derived name.
pub(crate) fn destination_path(target: &InstructionTarget, name: &str) -> PathBuf {
    if target.format.is_aggregate() {
        target.path.clone()
    } else {
        target.path.join(derive_relpath(name, target.format))
    }
}

/// Whether instruction `name` from `source` is installed at `target` from the
/// source file whose hash is `source_hash`, judged without reading that file:
/// for dir formats the file exists; for aggregate formats the managed block is
/// present (so a user-deleted block triggers a reinstall) and records
/// `source_hash` (so a lock that moved to another version of the source
/// triggers one too). A block that records no hash, written before blocks
/// carried one, counts as current only when `trust_unrecorded`.
pub(crate) fn dest_current(
    target: &InstructionTarget,
    name: &str,
    source: &str,
    source_hash: &str,
    trust_unrecorded: bool,
) -> bool {
    let dest = destination_path(target, name);
    if !dest.is_file() {
        return false;
    }
    if !target.format.is_aggregate() {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(&dest) else {
        return false;
    };
    let id = block_id(source, name);
    let (start, end) = markers(&id);
    if find_block(&text, &start, &end).is_none() {
        return false;
    }
    match block_source_hash(&text, &id) {
        Some(recorded) => recorded == source_hash,
        None => trust_unrecorded,
    }
}

pub(crate) fn ensure_parent_dirs(path: &Path) -> crate::error::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontmatter::parse;

    fn sample() -> Parsed {
        parse("---\ndescription: house style\nglobs: \"*.rs\"\nalwaysApply: true\n---\nUse tabs.\n")
            .unwrap()
    }

    #[test]
    fn relpaths_flatten_namespaces() {
        assert_eq!(
            derive_relpath("house:style", InstructionFormat::CursorMdc),
            PathBuf::from("house-style.mdc")
        );
        assert_eq!(
            derive_relpath("house:style", InstructionFormat::PlainMarkdownDir),
            PathBuf::from("house-style.md")
        );
    }

    #[test]
    fn cursor_mdc_reconstructs_frontmatter() {
        let rendered = render(&sample(), InstructionFormat::CursorMdc);
        assert!(rendered.starts_with("---\n"));
        assert!(rendered.contains("description: house style"));
        assert!(rendered.contains("globs: *.rs"));
        assert!(rendered.contains("alwaysApply: true"));
        assert!(rendered.contains("Use tabs."));
    }

    #[test]
    fn cursor_mdc_joins_globs_list() {
        let p = parse("---\nglobs:\n  - \"*.ts\"\n  - \"*.tsx\"\n---\nbody\n").unwrap();
        let rendered = render(&p, InstructionFormat::CursorMdc);
        assert!(rendered.contains("globs: *.ts, *.tsx"));
    }

    #[test]
    fn plain_dir_strips_frontmatter() {
        let rendered = render(&sample(), InstructionFormat::PlainMarkdownDir);
        assert!(!rendered.contains("description:"));
        assert!(rendered.contains("Use tabs."));
    }

    #[test]
    fn block_id_differs_per_source() {
        assert_ne!(
            block_id("https://x/a", "style"),
            block_id("https://x/b", "style")
        );
    }

    #[test]
    fn upsert_into_empty_file() {
        let out = upsert_block("", "style-abc", "h", "instruction body");
        assert_eq!(
            out,
            "<!-- kasetto:instruction:style-abc START -->\n<!-- kasetto:instruction:style-abc source-sha256:h -->\ninstruction body\n<!-- kasetto:instruction:style-abc END -->\n"
        );
    }

    #[test]
    fn block_records_its_source_hash() {
        let v1 = upsert_block("user.\n", "style-abc", "aaa", "v1");
        assert_eq!(block_source_hash(&v1, "style-abc"), Some("aaa"));
        let v2 = upsert_block(&v1, "style-abc", "bbb", "v2");
        assert_eq!(block_source_hash(&v2, "style-abc"), Some("bbb"));
        assert_eq!(v2.matches("source-sha256").count(), 1);
        assert_eq!(block_source_hash(&v2, "other-abc"), None);
    }

    #[test]
    fn block_without_a_source_line_records_no_hash() {
        let legacy = "<!-- kasetto:instruction:style-abc START -->\nbody\n<!-- kasetto:instruction:style-abc END -->\n";
        assert_eq!(block_source_hash(legacy, "style-abc"), None);
        // Rewriting it replaces the block in place rather than adding a second one
        let upgraded = upsert_block(legacy, "style-abc", "aaa", "body");
        assert_eq!(upgraded.matches("style-abc START").count(), 1);
        assert_eq!(block_source_hash(&upgraded, "style-abc"), Some("aaa"));
    }

    #[test]
    fn scan_skips_a_marker_quoted_inside_a_block() {
        let quoted = "see <!-- kasetto:instruction:other-1234abcd START --> in the docs";
        let text = upsert_block("user.\n", "style-0000abcd", "h", quoted);
        assert_eq!(
            scan_managed_block_ids(&text),
            vec!["style-0000abcd".to_string()]
        );
    }

    #[test]
    fn scan_skips_fenced_markers_with_crlf_and_longer_fences() {
        let example = "<!-- kasetto:instruction:style-1a2b3c4d START -->\r\nx\r\n<!-- kasetto:instruction:style-1a2b3c4d END -->\r\n";
        let text = format!("````md\r\n```\r\n{example}````  \r\n");
        assert!(scan_managed_blocks(&text).is_empty());
        let real = upsert_block(&text, "style-0000abcd", "h", "body");
        assert_eq!(
            scan_managed_block_ids(&real),
            vec!["style-0000abcd".to_string()]
        );
    }

    #[test]
    fn scan_keeps_finding_blocks_after_a_fence_left_open_inside_one() {
        let first = upsert_block("", "a-0000abcd", "h", "```rust\nunclosed");
        let both = upsert_block(&first, "b-0000abcd", "h", "beta");
        assert_eq!(
            scan_managed_block_ids(&both),
            vec!["a-0000abcd".to_string(), "b-0000abcd".to_string()]
        );
    }

    #[test]
    fn scan_reports_a_start_with_no_end_without_a_span() {
        let text = "<!-- kasetto:instruction:style-0000abcd START -->\nbody\n";
        let found = scan_managed_blocks(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "style-0000abcd");
        assert!(found[0].span.is_none());
        assert!(scan_managed_block_ids(text).is_empty());
    }

    #[test]
    fn upsert_appends_and_preserves_user_content() {
        let existing = "# CLAUDE.md\n\nMy own notes.\n";
        let out = upsert_block(existing, "style-abc", "h", "instruction body");
        assert!(out.starts_with("# CLAUDE.md\n\nMy own notes.\n"));
        assert!(out.contains("<!-- kasetto:instruction:style-abc START -->"));
        assert!(out.contains("instruction body"));
    }

    #[test]
    fn upsert_replaces_existing_block_only() {
        let existing = upsert_block("user text.\n", "style-abc", "h", "v1");
        let updated = upsert_block(&existing, "style-abc", "h", "v2");
        assert!(updated.contains("user text."));
        assert!(updated.contains("v2"));
        assert!(!updated.contains("v1"));
        assert_eq!(updated.matches("style-abc START").count(), 1);
    }

    #[test]
    fn remove_block_keeps_surrounding_content() {
        let existing = upsert_block("user text.\n", "style-abc", "h", "instruction body");
        let after = remove_block(&existing, "style-abc");
        assert!(after.contains("user text."));
        assert!(!after.contains("style-abc"));
        assert!(!after.contains("instruction body"));
    }

    #[test]
    fn two_instructions_coexist_in_one_file() {
        let one = upsert_block("", "a-1", "h", "alpha");
        let two = upsert_block(&one, "b-2", "h", "beta");
        assert!(two.contains("alpha"));
        assert!(two.contains("beta"));
        // Removing one leaves the other
        let only_b = remove_block(&two, "a-1");
        assert!(!only_b.contains("alpha"));
        assert!(only_b.contains("beta"));
    }

    #[test]
    fn updating_first_block_does_not_corrupt_second() {
        // Regression: a naive independent find(END) would match the FIRST END
        // and slice the wrong region when updating the first of two blocks
        let two = upsert_block(
            &upsert_block("top.\n", "a-1", "h", "alpha"),
            "b-2",
            "h",
            "beta",
        );
        let updated = upsert_block(&two, "a-1", "h", "alpha2");
        assert!(updated.contains("top."));
        assert!(updated.contains("alpha2"));
        assert!(updated.contains("beta"));
        assert_eq!(updated.matches("a-1 START").count(), 1);
        assert_eq!(updated.matches("b-2 START").count(), 1);
        assert_eq!(updated.matches("b-2 END").count(), 1);
    }

    #[test]
    fn body_containing_a_different_marker_string_is_safe() {
        // An instruction that documents kasetto's marker format (a DIFFERENT id) must not
        // confuse block detection for this id
        let body = "see <!-- kasetto:instruction:other-xyz END --> for the format";
        let out = upsert_block("user.\n", "style-abc", "h", body);
        // Update this block; the embedded other-id marker must not truncate it
        let updated = upsert_block(&out, "style-abc", "h", "clean body");
        assert!(updated.contains("clean body"));
        assert!(!updated.contains("see <!--"));
        assert!(updated.contains("user."));
        assert_eq!(updated.matches("style-abc START").count(), 1);
    }

    #[test]
    fn crlf_file_does_not_accrete_carriage_returns_on_update() {
        let existing = "# CLAUDE.md\r\n\r\nUser notes.\r\n";
        let v1 = upsert_block(existing, "style-abc", "h", "v1");
        let v2 = upsert_block(&v1, "style-abc", "h", "v2");
        assert!(v2.contains("User notes."));
        assert!(v2.contains("v2"));
        assert!(!v2.contains("v1"));
        // No stray blank-line / CR accretion across updates
        assert!(!v2.contains("\r\n\r\n\r\n"));
        assert_eq!(v2.matches("style-abc START").count(), 1);
    }

    #[test]
    fn scan_finds_managed_block_ids() {
        let one = upsert_block("user.\n", &block_id("https://x/a", "style"), "h", "alpha");
        let two = upsert_block(&one, &block_id("https://x/b", "house"), "h", "beta");
        let ids = scan_managed_block_ids(&two);
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&block_id("https://x/a", "style")));
        assert!(ids.contains(&block_id("https://x/b", "house")));
    }

    #[test]
    fn scan_ignores_prose_that_does_not_match_block_id_shape() {
        // A user paragraph that mentions the marker syntax with a non-conforming
        // id must not be picked up as a managed block
        let text = "Docs: wrap content in <!-- kasetto:instruction:EXAMPLE START --> ... END.\n";
        assert!(scan_managed_block_ids(text).is_empty());
    }

    #[test]
    fn scan_returns_empty_for_user_only_file() {
        assert!(scan_managed_block_ids("# CLAUDE.md\n\nJust my notes.\n").is_empty());
    }

    #[test]
    fn empty_body_round_trips() {
        let out = upsert_block("", "style-abc", "h", "\n\n");
        assert_eq!(
            out,
            "<!-- kasetto:instruction:style-abc START -->\n<!-- kasetto:instruction:style-abc source-sha256:h -->\n\n<!-- kasetto:instruction:style-abc END -->\n"
        );
        let removed = remove_block(&out, "style-abc");
        assert_eq!(removed, "");
    }
}
