//! Package that contains the Kasetto crate root: default config resolution, the
//! module tree, and the public entrypoint.

/// Default config file in the current directory when `--config` is omitted.
pub(crate) const DEFAULT_CONFIG_FILENAME: &str = "kasetto.yaml";
/// Default config file under the Kasetto XDG config directory (`init --global` writes here).
pub(crate) const DEFAULT_GLOBAL_CONFIG_FILENAME: &str = "kasetto.yaml";
/// Kasetto preferences file under the XDG config directory.
/// May contain a `source:` key pointing to a remote or absolute config path.
pub(crate) const PREFERENCES_FILENAME: &str = "config.yaml";

#[derive(serde::Deserialize)]
struct Preferences {
    source: Option<String>,
}

/// Resolve the default config path used when `--config` is omitted.
///
/// Priority:
/// 1. `$KASETTO_CONFIG` env var
/// 2. `./kasetto.yaml` (local project config)
/// 3. `source:` key in `$XDG_CONFIG_HOME/kasetto/config.yaml` (preferences file)
/// 4. `$XDG_CONFIG_HOME/kasetto/kasetto.yaml` (global config)
/// 5. `./kasetto.yaml` fallback
pub(crate) fn default_config_path() -> String {
    let (env_var, prefs_path, global_path) = config_locations();
    resolve_config_path(
        env_var,
        prefs_path.as_deref(),
        std::path::Path::new(DEFAULT_CONFIG_FILENAME).exists(),
        global_path.as_deref(),
    )
}

/// The config the user named as their default, the one `--config` resolves to
/// outside a folder holding `kasetto.yaml`: `$KASETTO_CONFIG`, the preferences
/// `source:`, then the global config when it exists.
pub(crate) fn designated_config_path() -> Option<String> {
    let (env_var, prefs_path, global_path) = config_locations();
    designated_config(env_var, prefs_path.as_deref(), global_path.as_deref())
}

fn config_locations() -> (
    Option<String>,
    Option<std::path::PathBuf>,
    Option<std::path::PathBuf>,
) {
    let env_var = std::env::var("KASETTO_CONFIG")
        .ok()
        .filter(|v| !v.is_empty());
    let config_dir = fsops::dirs_kasetto_config().ok();
    (
        env_var,
        config_dir.as_ref().map(|d| d.join(PREFERENCES_FILENAME)),
        config_dir.map(|d| d.join(DEFAULT_GLOBAL_CONFIG_FILENAME)),
    )
}

fn resolve_config_path(
    env_var: Option<String>,
    prefs_path: Option<&std::path::Path>,
    local_exists: bool,
    global_path: Option<&std::path::Path>,
) -> String {
    if env_var.is_none() && local_exists {
        return DEFAULT_CONFIG_FILENAME.to_string();
    }
    designated_config(env_var, prefs_path, global_path)
        .unwrap_or_else(|| DEFAULT_CONFIG_FILENAME.to_string())
}

fn designated_config(
    env_var: Option<String>,
    prefs_path: Option<&std::path::Path>,
    global_path: Option<&std::path::Path>,
) -> Option<String> {
    if env_var.is_some() {
        return env_var;
    }

    if let Some(path) = prefs_path
        && let Ok(text) = std::fs::read_to_string(path)
        && let Ok(prefs) = serde_yaml::from_str::<Preferences>(&text)
        && let Some(cfg) = prefs.source
    {
        return Some(cfg);
    }

    global_path
        .filter(|global| global.exists())
        .map(|global| global.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use std::fs;

    #[test]
    fn env_var_takes_highest_priority() {
        let result = resolve_config_path(
            Some("https://example.com/team.yaml".into()),
            None,
            true,
            None,
        );
        assert_eq!(result, "https://example.com/team.yaml");
    }

    #[test]
    fn preferences_file_source_used_when_no_env_var() {
        let dir = temp_dir("kasetto-prefs");
        fs::create_dir_all(&dir).unwrap();
        let prefs = dir.join("config.yaml");
        fs::write(&prefs, "source: https://example.com/remote.yaml\n").unwrap();

        let result = resolve_config_path(None, Some(&prefs), false, None);
        assert_eq!(result, "https://example.com/remote.yaml");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn env_var_beats_preferences_file() {
        let dir = temp_dir("kasetto-prefs-priority");
        fs::create_dir_all(&dir).unwrap();
        let prefs = dir.join("config.yaml");
        fs::write(&prefs, "source: https://example.com/prefs.yaml\n").unwrap();

        let result = resolve_config_path(
            Some("https://example.com/env.yaml".into()),
            Some(&prefs),
            false,
            None,
        );
        assert_eq!(result, "https://example.com/env.yaml");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_kasetto_yaml_beats_preferences_source() {
        let dir = temp_dir("kasetto-local-beats-prefs");
        fs::create_dir_all(&dir).unwrap();
        let prefs = dir.join("config.yaml");
        fs::write(&prefs, "source: https://example.com/prefs.yaml\n").unwrap();

        let result = resolve_config_path(None, Some(&prefs), true, None);
        assert_eq!(result, DEFAULT_CONFIG_FILENAME);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_kasetto_yaml_used_when_no_env_or_prefs() {
        let result = resolve_config_path(None, None, true, None);
        assert_eq!(result, DEFAULT_CONFIG_FILENAME);
    }

    #[test]
    fn global_config_used_when_local_absent() {
        let dir = temp_dir("kasetto-global");
        fs::create_dir_all(&dir).unwrap();
        let global = dir.join("kasetto.yaml");
        fs::write(&global, "agent: claude-code\nskills: []\n").unwrap();

        let result = resolve_config_path(None, None, false, Some(&global));
        assert_eq!(result, global.to_string_lossy());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_local_filename_when_nothing_exists() {
        let result = resolve_config_path(None, None, false, None);
        assert_eq!(result, DEFAULT_CONFIG_FILENAME);
    }

    #[test]
    fn missing_prefs_file_is_skipped_silently() {
        let dir = temp_dir("kasetto-no-prefs");
        let missing = dir.join("config.yaml");

        let result = resolve_config_path(None, Some(&missing), true, None);
        assert_eq!(result, DEFAULT_CONFIG_FILENAME);
    }

    #[test]
    fn prefs_file_without_source_key_is_skipped() {
        let dir = temp_dir("kasetto-prefs-no-source");
        fs::create_dir_all(&dir).unwrap();
        let prefs = dir.join("config.yaml");
        fs::write(&prefs, "some_other_key: value\n").unwrap();

        let result = resolve_config_path(None, Some(&prefs), true, None);
        assert_eq!(result, DEFAULT_CONFIG_FILENAME);

        let _ = fs::remove_dir_all(&dir);
    }
}

mod app;
mod audit;
mod banner;
mod cli;
mod colors;
mod commands;
mod error;
mod frontmatter;
mod fsops;
mod install_method;
mod instructions;
mod lock;
mod mcps;
mod model;
mod plugins;
mod profile;
mod prompts;
mod secrets;
mod source;
mod state;
mod subagents;
mod ui;
mod update_notifier;

pub use app::run;
pub use error::Result;
