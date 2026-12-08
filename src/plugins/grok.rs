//! Module that contains the Grok plugin CLI adapter and local ownership records.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::error::{Result, err};
use crate::fsops::{dirs_kasetto_data, resolve_path};
use crate::model::PluginSourceSpec;
use crate::source::is_local_source;

pub(crate) fn home(user_home: &Path) -> PathBuf {
    let home = std::env::var_os("GROK_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".grok"));
    std::path::absolute(&home).unwrap_or(home)
}

pub(crate) trait Runner {
    fn run(&self, args: &[&str]) -> Result<String>;
}

pub(crate) struct System<'a>(pub(crate) &'a Path);

impl Runner for System<'_> {
    fn run(&self, args: &[&str]) -> Result<String> {
        let out = Command::new("grok")
            .args(args)
            .env("GROK_HOME", self.0)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err(format!("cannot run Grok CLI: {e}")))?;
        if !out.status.success() {
            return Err(err(format!(
                "Grok plugin command failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Market {
    name: String,
    source: MarketSource,
    #[serde(default, rename = "gitRef")]
    git_ref: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
enum MarketSource {
    Local { path: PathBuf },
    Git { url: String },
}

impl MarketSource {
    fn argument(&self) -> &str {
        match self {
            Self::Local { path } => path.to_str().unwrap_or_default(),
            Self::Git { url } => url,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Installed {
    name: String,
    repo_key: String,
    source: String,
    marketplace: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct OwnedPlugin {
    id: String,
    hash: String,
    install: Installed,
}

#[derive(Default, Deserialize, Serialize)]
struct Profile {
    home: PathBuf,
    markets: Vec<Market>,
    plugins: Vec<OwnedPlugin>,
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    profiles: Vec<Profile>,
}

pub(crate) struct Session<'a> {
    runner: &'a dyn Runner,
    path: PathBuf,
    state: State,
    profile: usize,
    _guard: fs::File,
}

// Grok identifies installs using machine-local paths and registry keys. Keep
// them beside the global lock so cleanup can retry without making it nonportable.
fn state_path() -> Result<PathBuf> {
    Ok(dirs_kasetto_data()?.join("grok-plugins.json"))
}

fn read_state(path: &Path) -> Result<State> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(e.into()),
    }
}

fn markets(runner: &dyn Runner) -> Result<Vec<Market>> {
    Ok(serde_json::from_str(&runner.run(&[
        "plugin",
        "marketplace",
        "list",
        "--json",
    ])?)?)
}

fn installed(runner: &dyn Runner) -> Result<Vec<Installed>> {
    Ok(serde_json::from_str(
        &runner.run(&["plugin", "list", "--json"])?,
    )?)
}

impl<'a> Session<'a> {
    pub(crate) fn open(home: &Path, runner: &'a dyn Runner) -> Result<Self> {
        Self::at(home, runner, state_path()?)
    }

    fn at(home: &Path, runner: &'a dyn Runner, path: PathBuf) -> Result<Self> {
        let home = std::path::absolute(home)?;
        let guard_path = path.with_extension("lock");
        if let Some(parent) = guard_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(guard_path)?;
        guard.lock()?;
        let mut state = read_state(&path)?;
        let profile = match state.profiles.iter().position(|p| p.home == home) {
            Some(i) => i,
            None => {
                state.profiles.push(Profile {
                    home,
                    ..Profile::default()
                });
                state.profiles.len() - 1
            }
        };
        Ok(Self {
            runner,
            state,
            path,
            profile,
            _guard: guard,
        })
    }

    pub(crate) fn owns(&self, id: &str) -> bool {
        self.state.profiles[self.profile]
            .plugins
            .iter()
            .any(|plugin| plugin.id == id)
    }

    fn save(&self) -> Result<()> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| err("Grok ownership file has no parent"))?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(tmp.as_file_mut(), &self.state)?;
        tmp.persist(&self.path).map_err(|e| e.error)?;
        Ok(())
    }

    pub(crate) fn sync(
        &mut self,
        spec: &PluginSourceSpec,
        cfg_dir: &Path,
        id: &str,
        name: &str,
        hash: &str,
    ) -> Result<&'static str> {
        let (source, git_ref) = if is_local_source(&spec.source) {
            let mut path = resolve_path(cfg_dir, &spec.source);
            if let Some(sub) = &spec.sub_dir {
                path.push(sub);
            }
            (
                MarketSource::Local {
                    path: fs::canonicalize(path)?,
                },
                None,
            )
        } else {
            if spec.sub_dir.is_some() {
                return Err(err("Grok reads Git marketplaces at the repository root"));
            }
            (
                MarketSource::Git {
                    url: match crate::source::parse_repo_url(&spec.source)? {
                        crate::source::RepoUrl::GitHub {
                            host, owner, repo, ..
                        } if host == "github.com" => format!("https://github.com/{owner}/{repo}"),
                        _ => spec.source.clone(),
                    },
                },
                spec.git_ref.as_deref().or(spec.branch.as_deref()),
            )
        };
        let matches_source = |market: &&Market| market.source == source;
        let mut known = markets(self.runner)?;
        if let Some(market) = known.iter().find(matches_source)
            && market.git_ref.as_deref() != git_ref
        {
            self.repoint(market, &known)?;
            known = markets(self.runner)?;
            if known.iter().any(|entry| entry.source == source) {
                return Err(err("Grok did not remove the old marketplace ref"));
            }
        }
        let installs = installed(self.runner)?;
        let same_name: Vec<_> = installs.iter().filter(|p| p.name == name).collect();
        if same_name.len() > 1 {
            return Err(err(format!("Grok has multiple installs named {name}")));
        }

        if !known.iter().any(|market| market.source == source) {
            if !same_name.is_empty() {
                return Err(err(format!(
                    "Grok already has a plugin named {name} from another source"
                )));
            }
            let alias_hint = source
                .argument()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .trim_end_matches(".git");
            if known.iter().any(|entry| entry.name == alias_hint) {
                return Err(err(format!(
                    "Grok marketplace name {alias_hint} is already in use"
                )));
            }
            let mut args = vec!["plugin", "marketplace", "add", source.argument()];
            if let Some(reference) = git_ref {
                args.extend(["--git-ref", reference]);
            }
            self.runner.run(&args)?;
            known = markets(self.runner)?;
            let added = known
                .iter()
                .find(matches_source)
                .ok_or_else(|| err("Grok did not register the requested marketplace"))?;
            self.state.profiles[self.profile]
                .markets
                .push(added.clone());
            self.save()?;
        }

        let market = known
            .iter()
            .find(matches_source)
            .ok_or_else(|| err("Grok marketplace is missing"))?;
        if known.iter().filter(|m| m.name == market.name).count() != 1 {
            return Err(err(format!(
                "Grok marketplace name {} is ambiguous",
                market.name
            )));
        }
        let current = same_name.first().copied();
        if let Some(current) = current {
            if current.marketplace.as_deref() != Some(market.name.as_str()) {
                return Err(err(format!(
                    "Grok already has a plugin named {name} from another source"
                )));
            }
            let Some(owned) = self.state.profiles[self.profile]
                .plugins
                .iter()
                .find(|p| p.id == id && p.install == *current)
            else {
                return Ok("unchanged");
            };
            if hash.is_empty() || owned.hash == hash {
                return Ok("unchanged");
            }
            if matches!(market.source, MarketSource::Git { .. }) {
                self.runner
                    .run(&["plugin", "marketplace", "update", market.source.argument()])?;
            }
            self.runner.run(&["plugin", "update", name])?;
        } else {
            let selector = format!("{name}@{}", market.name);
            self.runner
                .run(&["plugin", "install", &selector, "--trust"])?;
        }
        let updated = installed(self.runner)?;
        let mut matches = updated.into_iter().filter(|p| p.name == name);
        let install = matches
            .next()
            .filter(|p| p.marketplace.as_deref() == Some(&market.name))
            .ok_or_else(|| err("Grok did not install the requested plugin"))?;
        if matches.next().is_some() {
            return Err(err("Grok returned multiple matching plugin installs"));
        }
        let plugins = &mut self.state.profiles[self.profile].plugins;
        plugins.retain(|p| p.id != id);
        plugins.push(OwnedPlugin {
            id: id.into(),
            hash: hash.into(),
            install,
        });
        self.save()?;
        Ok(if current.is_some() {
            "updated"
        } else {
            "installed"
        })
    }

    fn repoint(&mut self, market: &Market, known: &[Market]) -> Result<()> {
        let profile = &self.state.profiles[self.profile];
        if !profile.markets.contains(market)
            || known.iter().filter(|m| m.name == market.name).count() != 1
            || installed(self.runner)?.iter().any(|install| {
                install.marketplace.as_deref() == Some(&market.name)
                    && !profile
                        .plugins
                        .iter()
                        .any(|owned| &owned.install == install)
            })
        {
            return Err(err(
                "cannot change the ref of a Grok marketplace used by manual installs or registered outside Kasetto",
            ));
        }
        let keep = profile
            .plugins
            .iter()
            .filter(|owned| owned.install.marketplace.as_deref() != Some(&market.name))
            .map(|owned| owned.id.clone())
            .collect();
        self.prune(&keep, false)?;
        if installed(self.runner)?
            .iter()
            .any(|p| p.marketplace.as_deref() == Some(&market.name))
        {
            return Err(err("Grok marketplace still has installed plugins"));
        }
        self.runner
            .run(&["plugin", "marketplace", "remove", market.source.argument()])?;
        self.state.profiles[self.profile]
            .markets
            .retain(|entry| entry != market);
        self.save()
    }

    pub(crate) fn prune(&mut self, desired: &HashSet<String>, prune_markets: bool) -> Result<()> {
        let stale: Vec<_> = self.state.profiles[self.profile]
            .plugins
            .iter()
            .filter(|p| !desired.contains(&p.id))
            .map(|p| (p.id.clone(), p.install.clone()))
            .collect();
        for (id, old) in stale {
            let installs = installed(self.runner)?;
            let mut same_name = installs.iter().filter(|p| p.name == old.name);
            if same_name.next() == Some(&old) {
                if same_name.next().is_some() {
                    return Err(err(format!(
                        "Grok has multiple installs named {}",
                        old.name
                    )));
                }
                self.runner
                    .run(&["plugin", "uninstall", &old.name, "--confirm", "--keep-data"])?;
                if installed(self.runner)?.contains(&old) {
                    return Err(err(format!("Grok did not uninstall {}", old.name)));
                }
            } else if installs.contains(&old) {
                return Err(err(format!(
                    "Grok has multiple installs named {}",
                    old.name
                )));
            }
            self.state.profiles[self.profile]
                .plugins
                .retain(|p| p.id != id);
            self.save()?;
        }
        // Grok removes a marketplace's installed plugins along with the entry.
        // Leave the marketplace in place while any installed plugin still uses it.
        if prune_markets {
            let owned = self.state.profiles[self.profile].markets.clone();
            for market in owned {
                let known = markets(self.runner)?;
                if known.contains(&market) {
                    if installed(self.runner)?
                        .iter()
                        .any(|p| p.marketplace.as_deref() == Some(&market.name))
                    {
                        continue;
                    }
                    self.runner.run(&[
                        "plugin",
                        "marketplace",
                        "remove",
                        market.source.argument(),
                    ])?;
                    if markets(self.runner)?.contains(&market) {
                        return Err(err(format!(
                            "Grok did not remove marketplace {}",
                            market.name
                        )));
                    }
                }
                self.state.profiles[self.profile]
                    .markets
                    .retain(|m| m != &market);
                self.save()?;
            }
        }
        Ok(())
    }
}

pub(crate) fn clean() -> Result<()> {
    let path = state_path()?;
    for profile in read_state(&path)?.profiles {
        let runner = System(&profile.home);
        Session::at(&profile.home, &runner, path.clone())?.prune(&HashSet::new(), true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PluginsField;
    use std::cell::RefCell;

    struct Fake {
        market: Market,
        plugin: Installed,
        registered: RefCell<Vec<Market>>,
        plugins: RefCell<Vec<Installed>>,
        writes: RefCell<Vec<String>>,
        fail_uninstall: std::cell::Cell<bool>,
    }

    impl Runner for Fake {
        fn run(&self, args: &[&str]) -> Result<String> {
            match args {
                ["plugin", "marketplace", "list", "--json"] => {
                    Ok(serde_json::to_string(&*self.registered.borrow())?)
                }
                ["plugin", "list", "--json"] => Ok(serde_json::to_string(&*self.plugins.borrow())?),
                ["plugin", "marketplace", "add", _] => {
                    self.registered.borrow_mut().push(self.market.clone());
                    self.writes.borrow_mut().push("add".into());
                    Ok(String::new())
                }
                ["plugin", "install", "demo@catalog", "--trust"] => {
                    self.plugins.borrow_mut().push(self.plugin.clone());
                    self.writes.borrow_mut().push("install".into());
                    Ok(String::new())
                }
                ["plugin", "update", "demo"] => {
                    self.writes.borrow_mut().push("update".into());
                    Ok(String::new())
                }
                ["plugin", "uninstall", "demo", "--confirm", "--keep-data"] => {
                    if self.fail_uninstall.get() {
                        return Err(err("Grok uninstall failed"));
                    }
                    self.plugins.borrow_mut().clear();
                    self.writes.borrow_mut().push("uninstall".into());
                    Ok(String::new())
                }
                ["plugin", "marketplace", "remove", _] => {
                    self.registered.borrow_mut().clear();
                    self.writes.borrow_mut().push("remove".into());
                    Ok(String::new())
                }
                _ => panic!("unexpected Grok arguments: {args:?}"),
            }
        }
    }

    #[test]
    fn owns_only_new_installs_and_refuses_ambiguous_marketplaces() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().canonicalize().unwrap();
        let market = Market {
            name: "catalog".into(),
            source: MarketSource::Local { path: path.clone() },
            git_ref: None,
        };
        let runner = Fake {
            market,
            plugin: Installed {
                name: "demo".into(),
                repo_key: "demo-key".into(),
                source: "demo-source".into(),
                marketplace: Some("catalog".into()),
            },
            registered: RefCell::new(Vec::new()),
            plugins: RefCell::new(Vec::new()),
            writes: RefCell::new(Vec::new()),
            fail_uninstall: std::cell::Cell::new(false),
        };
        let spec = PluginSourceSpec {
            source: path.to_string_lossy().into_owned(),
            branch: None,
            git_ref: None,
            sub_dir: None,
            plugins: PluginsField::List(vec!["demo".into()]),
        };
        let receipt = path.join("receipts.json");
        let mut session = Session::at(&path, &runner, receipt.clone()).unwrap();
        assert_eq!(
            session.sync(&spec, &path, "id", "demo", "one").unwrap(),
            "installed"
        );
        drop(session);
        let mut session = Session::at(&path, &runner, receipt).unwrap();
        assert_eq!(
            session.sync(&spec, &path, "id", "demo", "one").unwrap(),
            "unchanged"
        );
        assert_eq!(
            session.sync(&spec, &path, "id", "demo", "two").unwrap(),
            "updated"
        );
        runner.fail_uninstall.set(true);
        assert!(session.prune(&HashSet::new(), true).is_err());
        assert_eq!(runner.plugins.borrow().len(), 1);
        assert_eq!(runner.registered.borrow().len(), 1);
        let receipt = session.path.clone();
        drop(session);
        let mut session = Session::at(&path, &runner, receipt).unwrap();
        assert!(session.owns("id"));
        runner.fail_uninstall.set(false);
        session.prune(&HashSet::new(), true).unwrap();
        assert_eq!(
            &*runner.writes.borrow(),
            &["add", "install", "update", "uninstall", "remove"]
        );

        runner.registered.borrow_mut().push(runner.market.clone());
        runner.plugins.borrow_mut().push(runner.plugin.clone());
        assert_eq!(
            session.sync(&spec, &path, "id", "demo", "three").unwrap(),
            "unchanged"
        );
        session.prune(&HashSet::new(), true).unwrap();
        assert_eq!(runner.plugins.borrow().len(), 1);
        let mut duplicate = runner.market.clone();
        duplicate.source = MarketSource::Local {
            path: path.join("different"),
        };
        runner.registered.borrow_mut().push(duplicate);
        assert!(session.sync(&spec, &path, "id", "demo", "four").is_err());
        assert_eq!(runner.writes.borrow().len(), 5);
    }
}
