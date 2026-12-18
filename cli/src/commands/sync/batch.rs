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
/// All configs load, and resolve their scope, lock and destinations, before
/// any of them syncs, so a typo, a config with no agent, or a shared lock
/// changes nothing. Then a unit that fails is reported and the rest still
/// run, and the run fails if any unit did. Each unit gets the protections of
/// a single sync, so a failed unit's lock still matches its files: see
/// [`sync_unit`].
pub(crate) fn run(configs: &[String], opts: &SyncOptions<'_>) -> Result<Outcome> {
    check_flags(opts)?;
    if opts.scope_override.is_some() {
        return Err(err(
            "`--project`/`--global` cannot be combined with several `--config`: \
             each config syncs in its own scope, so set `scope:` in the config instead",
        ));
    }
    let units = load_units(configs)?;
    let tally = sync_units(&units, opts)?;

    if opts.as_json {
        print_json(&tally.json)?;
    } else if tally.failed > 0 {
        crate::ui::eprint_error(
            &format!(
                "{} of {} {} failed",
                tally.failed,
                units.len(),
                pluralize(units.len(), "config", "configs")
            ),
            opts.plain || !crate::ui::color_stderr_enabled(),
        );
    }
    Ok(tally.outcome)
}

/// What a batch did, before the closing line or the JSON array is printed.
struct Tally {
    outcome: Outcome,
    failed: usize,
    /// One entry per unit under `--json`: its report, or `{config, error}`.
    json: Vec<serde_json::Value>,
}

/// Sync each unit and keep going past one that fails, whether it errors or
/// finishes with broken, failed or gate-failed assets.
fn sync_units(units: &[Unit], opts: &SyncOptions<'_>) -> Result<Tally> {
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
                // The default-scope refusal already opens with the config
                let line = if msg.starts_with(&unit.label) {
                    msg.clone()
                } else {
                    format!("{}: {msg}", unit.label)
                };
                crate::ui::eprint_error(&line, opts.plain || !crate::ui::color_stderr_enabled());
                if opts.as_json {
                    json.push(serde_json::json!({ "config": unit.label, "error": msg }));
                }
                outcome = Outcome::Failure;
                failed += 1;
            }
        }
    }
    Ok(Tally {
        outcome,
        failed,
        json,
    })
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
        let mut unit = load_unit(path, None)?;
        unit.in_batch = true;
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
    fn a_config_with_no_agent_and_no_destination_fails_the_whole_run_up_front() {
        let root = temp_dir("kasetto-batch-agentless");
        let a = write_config(&root.join("a"), "project");
        let bad = root.join("bad");
        fs::create_dir_all(&bad).unwrap();
        fs::write(bad.join("kasetto.yaml"), "scope: project\nskills: []\n").unwrap();

        let msg = load_units(&[a, bad.join("kasetto.yaml").to_string_lossy().into_owned()])
            .err()
            .unwrap()
            .to_string();

        assert!(msg.contains("must define either destination"), "{msg}");
        assert!(msg.contains("bad"), "the failing config is named: {msg}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn each_unit_is_guarded_by_its_own_scope_not_the_first_configs() {
        let root = temp_dir("kasetto-batch-guard");
        let scoped = write_config(&root.join("a"), "project");
        let scopeless = root.join("b/kasetto.yaml");
        fs::create_dir_all(root.join("b")).unwrap();
        fs::write(&scopeless, "agent:\n  - claude-code\nskills: []\n").unwrap();
        let scopeless = scopeless.to_string_lossy().into_owned();

        for configs in [[&scoped, &scopeless], [&scopeless, &scoped]] {
            let units = load_units(&[configs[0].clone(), configs[1].clone()]).unwrap();
            let guarded: Vec<_> = units.iter().map(|u| u.defaults_to_global).collect();
            assert_eq!(
                guarded,
                [configs[0] == &scopeless, configs[1] == &scopeless]
            );
            assert!(units.iter().all(|u| u.in_batch));
        }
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

    /// A dry run, so neither a lock nor the runtime state under the
    /// process-global cache dir is written while tests run in parallel.
    fn dry_json_opts() -> SyncOptions<'static> {
        SyncOptions {
            config_path: "",
            dry_run: true,
            quiet: true,
            as_json: true,
            plain: true,
            verbose: 0,
            scope_override: None,
            update: false,
            update_only: Vec::new(),
            update_local: false,
            locked: false,
            allow_missing_secrets: false,
            audit: None,
            no_audit: true,
            fail_on_unverified: false,
        }
    }

    fn project_config(dir: &std::path::Path, body: &str) -> String {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join("kasetto.yaml");
        fs::write(
            &path,
            format!("scope: project\nagent:\n  - claude-code\n{body}"),
        )
        .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn the_batch_keeps_going_past_an_erroring_and_a_broken_unit() {
        let root = temp_dir("kasetto-batch-loop");
        let pack = root.join("pack");
        fs::create_dir_all(pack.join("skills/hello")).unwrap();
        fs::write(
            pack.join("skills/hello/SKILL.md"),
            "---\nname: hello\ndescription: d\n---\nhi\n",
        )
        .unwrap();
        // The secrets file is read at sync time, not at load, so this unit
        // passes preflight and errors inside `sync_unit`
        let erroring = project_config(
            &root.join("err"),
            "secrets:\n  files: [creds.yaml]\nskills: []\n",
        );
        fs::write(root.join("err/creds.yaml"), "a: [unclosed\n").unwrap();
        let broken = project_config(
            &root.join("broken"),
            &format!(
                "skills:\n  - source: {}\n    skills: [missing]\n",
                pack.display()
            ),
        );
        let good = project_config(
            &root.join("good"),
            &format!(
                "skills:\n  - source: {}\n    skills: [hello]\n",
                pack.display()
            ),
        );
        let units = load_units(&[erroring, broken, good]).unwrap();

        let tally = sync_units(&units, &dry_json_opts()).unwrap();

        assert_eq!(tally.outcome, Outcome::Failure);
        assert_eq!(tally.failed, 2);
        assert_eq!(tally.json.len(), 3);
        assert_eq!(tally.json[0]["config"], units[0].label.as_str());
        let error = tally.json[0]["error"].as_str().unwrap();
        assert!(error.contains("invalid credentials YAML"), "{error}");
        assert_eq!(tally.json[1]["summary"]["broken"], 1);
        assert_eq!(tally.json[2]["config"], units[2].label.as_str());
        assert_eq!(tally.json[2]["summary"]["broken"], 0);
        assert!(tally.json[2].get("error").is_none());
        for unit in ["err", "broken", "good"] {
            assert!(!root.join(unit).join("kasetto.lock").exists());
            assert!(!root.join(unit).join(".claude").exists());
        }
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
