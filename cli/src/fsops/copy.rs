//! Module that contains recursive directory copying with symlink resolution and a depth limit.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Result, err};

const MAX_COPY_DEPTH: u32 = 32;

/// Copy `src` into a fresh `dst`, resolving symlinks into regular files.
///
/// A symlink whose target resolves outside `src` is skipped, not followed: a
/// source tree must not be able to copy `~/.ssh` or any other file the user can
/// read into an agent's folder. Links that stay inside `src` copy as before.
pub(crate) fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    fs::create_dir_all(dst)?;
    let root = fs::canonicalize(src)?;
    copy_dir_contents(src, dst, &root, 0)
}

/// The canonical target of the symlink at `link`, or `None` when it resolves
/// outside `root` (which must itself be canonical, so `/var` vs `/private/var`
/// on macOS cannot fake an escape). Shared with `fsops::hash` so the digest
/// covers exactly the files `copy_dir` installs.
pub(super) fn resolve_link_within(link: &Path, root: &Path) -> Result<Option<PathBuf>> {
    let resolved = fs::canonicalize(link)?;
    Ok(resolved.starts_with(root).then_some(resolved))
}

fn copy_dir_contents(src: &Path, dst: &Path, root: &Path, depth: u32) -> Result<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(err(format!(
            "copy depth limit ({MAX_COPY_DEPTH}) exceeded, possible symlink cycle at {}",
            src.display()
        )));
    }
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let target = dst.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            let Some(resolved) = resolve_link_within(&src_path, root)? else {
                continue;
            };
            let meta = fs::metadata(&resolved)?;
            if meta.is_dir() {
                fs::create_dir_all(&target)?;
                copy_dir_contents(&resolved, &target, root, depth + 1)?;
            } else {
                copy_file(&resolved, &target)?;
            }
        } else if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_dir_contents(&src_path, &target, root, depth + 1)?;
        } else {
            copy_file(&src_path, &target)?;
        }
    }
    Ok(())
}

fn copy_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    // fs::copy uses kernel-level copy where available and preserves
    // permissions, so executable scripts inside skills keep their +x bit
    fs::copy(src, dst)?;
    // A propagated READONLY attribute would wedge every later re-sync on
    // Windows: remove_dir_all fails with PermissionDenied on read-only files
    // Unix is unaffected (unlink is governed by the parent dir)
    // clippy warns that clearing readonly makes a file world-writable, which is
    // a Unix concern; this block is Windows-only, where it clears the READONLY
    // attribute and nothing more
    #[cfg(windows)]
    #[allow(clippy::permissions_set_readonly_false)]
    {
        let mut perms = fs::metadata(dst)?.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            fs::set_permissions(dst, perms)?;
        }
    }
    Ok(())
}

// Every case here needs symlinks or Unix permission bits, so the module and its
// imports are Unix-only rather than each test being gated individually
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;

    #[test]
    fn copy_dir_preserves_executable_bit() {
        use std::os::unix::fs::PermissionsExt;

        let src = temp_dir("kasetto-copy-perm-src");
        fs::create_dir_all(&src).expect("create src");
        let script = src.join("run.sh");
        fs::write(&script, "#!/bin/sh\n").expect("write script");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");

        let dst = temp_dir("kasetto-copy-perm-dst");
        copy_dir(&src, &dst).expect("copy dir");

        let mode = fs::metadata(dst.join("run.sh"))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "executable bit must survive the copy");

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dst);
    }

    #[test]
    fn copy_dir_follows_symlinked_directories() {
        use std::os::unix::fs::symlink;

        let src = temp_dir("kasetto-copy-src");
        let refs_dir = src.join("references");
        fs::create_dir_all(&refs_dir).expect("create refs");
        fs::write(refs_dir.join("guide.md"), "hello").expect("write file");
        symlink("references", src.join("linked-references")).expect("create symlink");

        let dst = temp_dir("kasetto-copy-dst");
        copy_dir(&src, &dst).expect("copy dir");

        assert!(dst.join("linked-references/guide.md").is_file());
        assert!(dst.join("references/guide.md").is_file());

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dst);
    }

    /// A cache populated before link entries were skipped can still hold a
    /// link that points out of the tree. Copying it must not pull the target in.
    #[test]
    fn copy_dir_skips_symlinks_that_escape_the_source() {
        use std::os::unix::fs::symlink;

        let base = temp_dir("kasetto-copy-escape");
        let outside = base.join("outside");
        fs::create_dir_all(&outside).expect("create outside");
        fs::write(outside.join("id_rsa"), "secret").expect("write secret");
        let src = base.join("skill");
        fs::create_dir_all(&src).expect("create src");
        fs::write(src.join("SKILL.md"), "# s").expect("write skill");
        symlink(&outside, src.join("dir-link")).expect("dir link");
        symlink(outside.join("id_rsa"), src.join("file-link")).expect("file link");
        symlink("../outside/id_rsa", src.join("relative-link")).expect("relative link");

        let dst = base.join("dst");
        copy_dir(&src, &dst).expect("copy dir");

        assert!(dst.join("SKILL.md").is_file());
        assert!(!dst.join("dir-link").exists());
        assert!(!dst.join("file-link").exists());
        assert!(!dst.join("relative-link").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
