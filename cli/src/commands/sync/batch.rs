//! Module that contains `kasetto sync` over several configs at once, each
//! synced as an independent unit with its own lock.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use crate::colors::{RESET, SECONDARY};
use crate::commands::Outcome;
use crate::error::{Result, err};
use crate::model::Scope;
use crate::ui::{pluralize, print_json};

use super::{SyncOptions, Unit, check_flags, finish, load_unit, print_synced, sync_unit};

/// Sync every config in `configs`, in order.
///
/// All configs load and validate before any of them syncs, so a typo or a
/// conflict changes nothing. Then a unit that fails is reported and the rest
/// still run; it keeps the lock it started with, so its stale cleanup never
/// runs and nothing it owns is pruned. The run fails if any unit did.
pub(crate) fn run(configs: &[String], opts: &SyncOptions<'_>) -> Result<Outcome> {
    check_flags(opts)?;
    if opts.scope_override.is_some() {
        return Err(err(
            "`--project`/`--global` cannot be combined with several `--config`: \
             each config syncs in its own scope, so set `scope:` in the config instead",
        ));
    }
    let units = load_units(configs)?;

    let mut outcome = Outcome::Success;
    let mut failed = 0usize;
    let mut json = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        if !opts.as_json && !opts.quiet {
            print_unit_header(&unit.label, i == 0, opts.plain);
        }
        match sync_unit(unit, opts, Instant::now()) {
            Ok(synced) => {
                if opts.as_json {
                    json.push(serde_json::to_value(&synced.report)?);
                } else if !opts.quiet {
                    print_synced(&synced, opts);
                }
                if finish(&synced.report, opts.plain) == Outcome::Failure {
                    outcome = Outcome::Failure;
                    failed += 1;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                crate::ui::eprint_error(
                    &format!("{}: {msg}", unit.label),
                    opts.plain || !crate::ui::color_stderr_enabled(),
                );
                if opts.as_json {
                    json.push(serde_json::json!({ "config": unit.label, "error": msg }));
                }
                outcome = Outcome::Failure;
                failed += 1;
            }
        }
    }

    if opts.as_json {
        print_json(&json)?;
    } else if failed > 0 {
        crate::ui::eprint_error(
            &format!(
                "{failed} of {} {} failed",
                units.len(),
                pluralize(units.len(), "config", "configs")
            ),
            opts.plain || !crate::ui::color_stderr_enabled(),
        );
    }
    Ok(outcome)
}

/// Load every config and check that no two share a lock. A shared lock is
/// refused, not merged: each sync prunes whatever its lock holds that its own
/// config does not ask for, so two configs over one lock (two global configs,
/// one file listed twice, two remote project configs rooted at the cwd)
/// would uninstall each other's assets on every run.
fn load_units(configs: &[String]) -> Result<Vec<Unit>> {
    let mut units: Vec<Unit> = Vec::with_capacity(configs.len());
    let mut owners: HashMap<PathBuf, usize> = HashMap::new();
    for path in configs {
        let unit = load_unit(path, None)?;
        let lock = unit.lock_path()?;
        if let Some(&first) = owners.get(&lock) {
            return Err(shared_lock_error(&units[first], &unit, &lock));
        }
        owners.insert(lock, units.len());
        units.push(unit);
    }
    Ok(units)
}

/// Two global units are almost always a project config that left out `scope:`
/// and so fell back to global, which the generic wording does not reveal.
fn shared_lock_error(first: &Unit, second: &Unit, lock: &std::path::Path) -> crate::error::Error {
    if first.scope == Scope::Global && second.scope == Scope::Global {
        return err(format!(
            "{} and {} both sync in global scope, so they would share the global lock {}: \
             a config without `scope:` is global, so give each project's config `scope: project` \
             and list the global config once. Configs are never merged; \
             share content between them with `extends:`",
            first.label,
            second.label,
            lock.display()
        ));
    }
    err(format!(
        "{} and {} would share the lock {}: each config needs its own lock, \
         so list each project once",
        first.label,
        second.label,
        lock.display()
    ))
}

fn print_unit_header(label: &str, first: bool, plain: bool) {
    if !first {
        println!();
    }
    if plain || !crate::ui::color_stdout_enabled() {
        println!("config: {label}");
    } else {
        println!("{SECONDARY}config:{RESET} {label}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsops::temp_dir;
    use std::fs;

    fn write_config(dir: &std::path::Path, scope: &str) -> String {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join("kasetto.yaml");
        fs::write(
            &path,
            format!("scope: {scope}\nagent:\n  - claude-code\nskills: []\n"),
        )
        .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_global_config_and_several_projects_each_get_their_own_lock() {
        let root = temp_dir("kasetto-batch-ok");
        let global = write_config(&root.join("global"), "global");
        let a = write_config(&root.join("a"), "project");
        let b = write_config(&root.join("b"), "project");

        let units = load_units(&[global, a, b]).unwrap();

        assert_eq!(units.len(), 3);
        assert_eq!(units[0].scope, Scope::Global);
        assert_eq!(
            units[1].lock_path().unwrap(),
            fs::canonicalize(root.join("a"))
                .unwrap()
                .join("kasetto.lock")
        );
        assert_eq!(
            units[2].lock_path().unwrap(),
            fs::canonicalize(root.join("b"))
                .unwrap()
                .join("kasetto.lock")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn two_global_configs_are_refused_because_they_share_the_global_lock() {
        let root = temp_dir("kasetto-batch-two-global");
        let g1 = write_config(&root.join("g1"), "global");
        let g2 = write_config(&root.join("g2"), "global");

        let msg = load_units(&[g1, g2]).err().unwrap().to_string();

        assert!(msg.contains("would share the global lock"), "{msg}");
        assert!(msg.contains("g1") && msg.contains("g2"), "{msg}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_config_without_scope_is_refused_with_the_fix_named() {
        let root = temp_dir("kasetto-batch-scopeless");
        let global = write_config(&root.join("global"), "global");
        let project = root.join("p");
        fs::create_dir_all(&project).unwrap();
        let scopeless = project.join("kasetto.yaml");
        fs::write(&scopeless, "agent:\n  - claude-code\nskills: []\n").unwrap();

        let msg = load_units(&[global, scopeless.to_string_lossy().into_owned()])
            .err()
            .unwrap()
            .to_string();

        assert!(msg.contains("both sync in global scope"), "{msg}");
        assert!(msg.contains("`scope: project`"), "{msg}");
        assert!(!project.join("kasetto.lock").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_same_project_listed_twice_is_refused() {
        let root = temp_dir("kasetto-batch-dup");
        let a = write_config(&root.join("a"), "project");
        let same_file_other_spelling = root.join("a/../a/kasetto.yaml");

        let msg = load_units(&[a, same_file_other_spelling.to_string_lossy().into_owned()])
            .err()
            .unwrap()
            .to_string();

        assert!(msg.contains("would share the lock"), "{msg}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_config_fails_the_whole_run_before_anything_syncs() {
        let root = temp_dir("kasetto-batch-missing");
        let a = write_config(&root.join("a"), "project");
        let missing = root
            .join("nope/kasetto.yaml")
            .to_string_lossy()
            .into_owned();

        let msg = load_units(&[a, missing]).err().unwrap().to_string();

        assert!(msg.contains("config not found"), "{msg}");
        assert!(!root.join("nope").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_scope_flag_is_refused_with_several_configs() {
        let root = temp_dir("kasetto-batch-scope-flag");
        let a = write_config(&root.join("a"), "project");
        let b = write_config(&root.join("b"), "project");
        let opts = SyncOptions {
            config_path: "",
            dry_run: true,
            quiet: true,
            as_json: false,
            plain: true,
            verbose: 0,
            scope_override: Some(Scope::Global),
            update: false,
            update_only: Vec::new(),
            update_local: false,
            locked: false,
            allow_missing_secrets: false,
            audit: None,
            no_audit: false,
            fail_on_unverified: false,
        };

        let msg = run(&[a, b], &opts).err().unwrap().to_string();

        assert!(msg.contains("set `scope:` in the config"), "{msg}");
        assert!(!root.join("a/kasetto.lock").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
