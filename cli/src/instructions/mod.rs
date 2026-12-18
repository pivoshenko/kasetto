//! Package that contains instruction (CLAUDE.md / .cursor/rules / AGENTS.md ...)
//! parsing and per-agent transforms.
//!
//! An instruction source is Markdown with optional YAML frontmatter, the same shape as a
//! slash command. The divergence from commands is the destination: some agents
//! take a single shared file that many instructions merge into (`AggregateMarkdown`,
//! handled with managed `<!-- kasetto:instruction:ID ... -->` comment blocks so user
//! hand-edits survive), while others take a directory of one file per instruction.

mod transform;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Result, err};
use crate::frontmatter::parse;
use crate::fsops::{hash_file, resolve_dest};
use crate::lock::LockFile;
use crate::model::InstructionTarget;

#[cfg(test)]
pub(crate) use transform::scan_managed_block_ids;
pub(crate) use transform::{block_id, dest_current, destination_path, scan_managed_blocks};

/// Read an instruction source file, parse it, and write the transformed output to
/// `target`. For dir formats this writes a per-instruction file; for aggregate formats
/// it inserts/updates this instruction's managed block in the shared file, preserving
/// everything else. `source_url` + `name` key the managed block.
///
/// Returns the absolute path of the file that was written.
pub(crate) fn apply_instruction(
    source: &Path,
    target: &InstructionTarget,
    source_url: &str,
    name: &str,
) -> Result<PathBuf> {
    let (dest, contents) = render_instruction(source, target, source_url, name)?;
    transform::ensure_parent_dirs(&dest)?;
    fs::write(&dest, contents).map_err(|e| {
        err(format!(
            "failed to write instruction {}: {e}",
            dest.display()
        ))
    })?;
    Ok(dest)
}

/// Whether `target` holds instruction `name` exactly as [`apply_instruction`]
/// would write it from `source`: for an aggregate file, whether upserting its
/// managed block would leave the file as it is.
pub(crate) fn instruction_installed(
    source: &Path,
    target: &InstructionTarget,
    source_url: &str,
    name: &str,
) -> bool {
    render_instruction(source, target, source_url, name).is_ok_and(|(dest, contents)| {
        fs::read_to_string(dest).is_ok_and(|on_disk| on_disk == contents)
    })
}

/// The path `target` installs instruction `name` at, and what that file holds
/// once it is installed.
fn render_instruction(
    source: &Path,
    target: &InstructionTarget,
    source_url: &str,
    name: &str,
) -> Result<(PathBuf, String)> {
    let text = fs::read_to_string(source).map_err(|e| {
        err(format!(
            "failed to read instruction source {}: {e}",
            source.display()
        ))
    })?;
    let content = transform::render(&parse(&text)?, target.format);
    let dest = destination_path(target, name);
    if !target.format.is_aggregate() {
        return Ok((dest, content));
    }
    let existing = fs::read_to_string(&dest).unwrap_or_default();
    let merged = transform::upsert_block(
        &existing,
        &block_id(source_url, name),
        &hash_file(source)?,
        &content,
    );
    Ok((dest, merged))
}

/// The id of the managed block every instruction entry in `lock` owns.
pub(crate) fn owned_block_ids(lock: &LockFile) -> HashSet<String> {
    lock.assets
        .values()
        .filter(|a| a.kind == "instructions")
        .map(|a| block_id(&a.source, &a.name))
        .collect()
}

/// Every aggregate file `lock` records an instruction in (its `agg:`
/// destinations, resolved against `root`), followed by `targets`' aggregate
/// files, without duplicates.
pub(crate) fn aggregate_files(
    lock: &LockFile,
    root: &Path,
    targets: &[InstructionTarget],
) -> Vec<PathBuf> {
    let recorded = lock
        .assets
        .values()
        .filter(|a| a.kind == "instructions")
        .flat_map(|a| a.destination.split(','))
        .filter_map(|token| token.strip_prefix("agg:"))
        .map(|rel| resolve_dest(rel, root));
    let configured = targets
        .iter()
        .filter(|t| t.format.is_aggregate())
        .map(|t| t.path.clone());
    let mut seen = HashSet::new();
    recorded
        .chain(configured)
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

/// Strip from the aggregate file at `path` every complete managed block whose
/// id is not in `owned` but whose instruction name is in `names`, and return
/// the ids it found to strip, each once. Such a block is one kasetto wrote
/// under a key no lock entry carries any more, such as the old key of a source
/// that moved, so nothing else would ever remove it. A block under a name the
/// lock never had is left alone: it may be a user's example or another lock's
/// block. With `dry_run` the file is left as it is.
pub(crate) fn prune_unowned_blocks(
    path: &Path,
    owned: &HashSet<String>,
    names: &HashSet<String>,
    dry_run: bool,
) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    let mut spans = Vec::new();
    for block in scan_managed_blocks(&text) {
        let Some(span) = block.span else { continue };
        if owned.contains(&block.id) || !names.contains(block_name(&block.id)) {
            continue;
        }
        if !ids.contains(&block.id) {
            ids.push(block.id);
        }
        spans.push(span);
    }
    if !dry_run && !spans.is_empty() {
        // Last block first, so each span still points at the bytes it names
        let stripped = spans
            .into_iter()
            .rev()
            .fold(text, |acc, span| transform::remove_span(&acc, span));
        let _ = fs::write(path, stripped);
    }
    ids
}

/// The instruction name a managed block id carries: the id without its
/// `-<8 hex>` source suffix.
pub(crate) fn block_name(id: &str) -> &str {
    id.rsplit_once('-').map_or(id, |(name, _)| name)
}

/// The token stored in the lock `destination` CSV for one written instruction file:
/// `agg:<rel>` for a shared aggregate file (teardown strips this instruction's block)
/// or `file:<rel>` for a standalone per-instruction file (teardown deletes it).
pub(crate) fn dest_token(target: &InstructionTarget, rel: &str) -> String {
    if target.format.is_aggregate() {
        format!("agg:{rel}")
    } else {
        format!("file:{rel}")
    }
}

/// Reverse one stored destination token: strip the instruction's managed block from a
/// shared aggregate file (never deleting the user-owned file), or delete a
/// standalone per-instruction file. `source_url` + `name` recompute the block id.
pub(crate) fn teardown_dest(token: &str, source_url: &str, name: &str, root: &Path) {
    // Only the known `agg:`/`file:` prefixes are stripped; splitting on the
    // first `:` would mangle an absolute Windows destination (`C:\...`), which
    // `relativize_dest` stores verbatim when the dest is outside the scope root
    if let Some(rel) = token.strip_prefix("agg:") {
        let path = resolve_dest(rel, root);
        if path.is_file()
            && let Ok(text) = fs::read_to_string(&path)
        {
            let stripped = transform::remove_block(&text, &block_id(source_url, name));
            let _ = fs::write(&path, stripped);
        }
    } else {
        // `file:<rel>` (or a bare path, for forward-compat) means delete the file
        let rel = token.strip_prefix("file:").unwrap_or(token);
        let path = resolve_dest(rel, root);
        if path.is_file() {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use crate::model::InstructionFormat;

    #[test]
    fn apply_instruction_writes_cursor_mdc_file() {
        let src_dir = temp_dir("kasetto-instruction-src");
        fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("style.mdc");
        fs::write(&src, "---\ndescription: hi\nglobs: \"*.rs\"\n---\nbody\n").unwrap();

        let dst_dir = temp_dir("kasetto-instruction-dst");
        let target = InstructionTarget {
            path: dst_dir.clone(),
            format: InstructionFormat::CursorMdc,
        };
        let out = apply_instruction(&src, &target, "https://x/a", "style").unwrap();
        assert!(out.ends_with("style.mdc"));
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.contains("description: hi"));
        assert!(text.contains("globs: *.rs"));

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn apply_instruction_aggregate_preserves_user_content_then_teardown() {
        let src_dir = temp_dir("kasetto-instruction-agg-src");
        fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("style.md");
        fs::write(&src, "---\ndescription: hi\n---\nUse tabs.\n").unwrap();

        let proj = temp_dir("kasetto-instruction-agg-proj");
        fs::create_dir_all(&proj).unwrap();
        let claude = proj.join("CLAUDE.md");
        fs::write(&claude, "# Project\n\nUser paragraph.\n").unwrap();

        let target = InstructionTarget {
            path: claude.clone(),
            format: InstructionFormat::AggregateMarkdown,
        };
        let out = apply_instruction(&src, &target, "https://x/a", "style").unwrap();
        assert_eq!(out, claude);
        let text = fs::read_to_string(&claude).unwrap();
        assert!(text.contains("User paragraph."));
        assert!(text.contains("Use tabs."));
        assert!(dest_current(
            &target,
            "style",
            "https://x/a",
            &hash_file(&src).unwrap(),
            false
        ));

        // Re-apply is idempotent (still one block)
        apply_instruction(&src, &target, "https://x/a", "style").unwrap();
        let text2 = fs::read_to_string(&claude).unwrap();
        assert_eq!(text2.matches(" START -->").count(), 1);

        // Teardown strips the block but keeps the user file + content
        let token = dest_token(&target, "CLAUDE.md");
        teardown_dest(&token, "https://x/a", "style", &proj);
        let after = fs::read_to_string(&claude).unwrap();
        assert!(after.contains("User paragraph."));
        assert!(!after.contains("Use tabs."));
        assert!(claude.is_file());

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&proj);
    }
}
