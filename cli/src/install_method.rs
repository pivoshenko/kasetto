//! Module that contains the best-guess install method, read from the path of the running executable.
//!
//! The update notice uses it to suggest the right upgrade command, and the shared
//! HTTP client reports it as the User-Agent channel.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallMethod {
    Homebrew,
    Scoop,
    Cargo,
    Installer,
}

impl InstallMethod {
    /// Channel token for the User-Agent, as the install and usage contract names it.
    pub(crate) fn channel(self) -> &'static str {
        match self {
            InstallMethod::Homebrew => "brew",
            InstallMethod::Scoop => "scoop",
            InstallMethod::Cargo => "cargo",
            InstallMethod::Installer => "installer",
        }
    }
}

/// Install method of the running executable, or `None` when its path matches no known layout.
pub(crate) fn detect() -> Option<InstallMethod> {
    let exe = std::env::current_exe().ok()?;
    // Intel Homebrew runs through a /usr/local/bin symlink into the Cellar
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    classify(&exe.to_string_lossy())
}

pub(crate) fn classify(path: &str) -> Option<InstallMethod> {
    // Windows paths use backslashes and are case-insensitive
    let path = path.replace('\\', "/").to_ascii_lowercase();
    let has = |needle: &str| path.contains(needle);
    if has("/cellar/") || has("/opt/homebrew/") || has("/homebrew/") || has("/linuxbrew/") {
        Some(InstallMethod::Homebrew)
    } else if has("/scoop/") {
        Some(InstallMethod::Scoop)
    } else if has("/.cargo/bin/") || has("/cargo/bin/") {
        Some(InstallMethod::Cargo)
    } else if has("/.local/bin/") {
        // the default directory of scripts/install.sh and scripts/install.ps1
        Some(InstallMethod::Installer)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_homebrew() {
        for path in [
            "/opt/homebrew/bin/kasetto",
            "/usr/local/Cellar/kasetto/2.8.1/bin/kasetto",
            "/home/linuxbrew/.linuxbrew/bin/kasetto",
        ] {
            assert_eq!(classify(path), Some(InstallMethod::Homebrew), "{path}");
        }
    }

    #[test]
    fn detects_scoop() {
        assert_eq!(
            classify(r"C:\Users\Me\scoop\apps\kasetto\current\kasetto.exe"),
            Some(InstallMethod::Scoop)
        );
        assert_eq!(
            classify(r"C:\Users\Me\scoop\shims\kst.exe"),
            Some(InstallMethod::Scoop)
        );
    }

    #[test]
    fn detects_cargo() {
        assert_eq!(
            classify("/home/me/.cargo/bin/kasetto"),
            Some(InstallMethod::Cargo)
        );
        assert_eq!(
            classify(r"C:\Users\Me\.cargo\bin\kasetto.exe"),
            Some(InstallMethod::Cargo)
        );
    }

    #[test]
    fn detects_installer() {
        assert_eq!(
            classify("/home/me/.local/bin/kasetto"),
            Some(InstallMethod::Installer)
        );
        assert_eq!(
            classify(r"C:\Users\Me\.local\bin\kasetto.exe"),
            Some(InstallMethod::Installer)
        );
    }

    #[test]
    fn unknown_layout_is_none() {
        assert_eq!(classify("/usr/local/bin/kasetto"), None);
        assert_eq!(classify("/src/kasetto/cli/target/debug/kasetto"), None);
        assert_eq!(classify(""), None);
    }

    #[test]
    fn channel_tokens_match_the_contract() {
        assert_eq!(InstallMethod::Homebrew.channel(), "brew");
        assert_eq!(InstallMethod::Scoop.channel(), "scoop");
        assert_eq!(InstallMethod::Cargo.channel(), "cargo");
        assert_eq!(InstallMethod::Installer.channel(), "installer");
    }
}
