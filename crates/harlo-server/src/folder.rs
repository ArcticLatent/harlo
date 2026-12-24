//! What a folder sees: the global configuration with the project's own
//! config files laid over it, the config folders, and the agents they make.
//!
//! The project's permission rules aren't laid over the person's: they stay
//! a layer of their own, which can hold an agent back and never lets
//! through what the person refuses.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};

use harlo_engine::agents::{self, Agent};
use harlo_engine::{Config, Rule};
use harlo_engine::{merge_config, project_config_files, read_config_document};
use serde_json::{Value, json};

use crate::plugins::Loaded;
use crate::server::Server;

/// The configuration as a folder sees it.
#[derive(Debug)]
pub(crate) struct Folder {
    /// The configuration, merged. Its permission rules are the person's
    /// alone; the project's are in `rules`.
    pub config: Config,
    /// The permission rules in the project's own config files.
    pub rules: Vec<Rule>,
    /// The sign-in that supplied the catalog's `OpenAI` provider, if any.
    pub chatgpt: Option<String>,
    /// The config documents it was merged from, global first.
    pub documents: Vec<(PathBuf, Value)>,
    /// The config folders: the global one, then the project's `.harlo`
    /// folders from its root down.
    pub dirs: Vec<PathBuf>,
    /// The folders of the plugins in use, whose skills and commands are
    /// read.
    pub plugins: Vec<PathBuf>,
    /// The agents, built-in and configured.
    pub agents: Vec<Agent>,
    /// What the project's own config asks for that the person hasn't
    /// allowed, and so isn't in any of the above.
    pub withheld: Option<crate::trust::Withheld>,
}

impl Folder {
    /// The agent chosen, else Build, else the first.
    pub fn agent(&self, chosen: Option<&str>) -> Agent {
        chosen
            .and_then(|id| self.agents.iter().find(|a| a.id == id))
            .or_else(|| self.agents.iter().find(|a| a.id == agents::DEFAULT))
            .or_else(|| self.agents.first())
            .cloned()
            .unwrap_or_else(fallback)
    }

    /// The agents other agents can hand a task, `(id, what for)`.
    pub fn subagents(&self) -> Vec<(String, String)> {
        self.agents
            .iter()
            .filter(|a| a.mode.takes_tasks() && !a.hidden)
            .map(|a| (a.id.clone(), a.description.clone()))
            .collect()
    }

    /// The agents, as the server lists them.
    pub fn agents_json(&self) -> Vec<Value> {
        self.agents
            .iter()
            .map(|a| {
                let rules = [&*a.rules, &a.project_rules].concat();
                let mut agent = json!({
                    "id": a.id, "name": a.name, "description": a.description,
                    "mode": a.mode.as_str(), "hidden": a.hidden, "permissions": rules,
                    "request": { "settings": {}, "headers": {}, "body": {} },
                });
                if let Some(system) = &a.system {
                    agent["system"] = json!(system);
                }
                if let Some(color) = &a.color {
                    agent["color"] = json!(color);
                }
                if let Some(model) = &a.model {
                    agent["model"] = json!(model);
                }
                agent
            })
            .collect()
    }

    /// The config entries: the global document
    /// and folder, then the project's documents and folders.
    pub fn entries(&self) -> Vec<Value> {
        let document = |(path, info): &(PathBuf, Value)| json!({ "type": "document", "path": path, "info": info });
        let directory = |dir: &PathBuf| json!({ "type": "directory", "path": dir });
        let global = usize::from(self.config.source.is_some()).min(self.documents.len());
        let mut out: Vec<Value> = self.documents[..global].iter().map(document).collect();
        out.extend(self.dirs.first().map(directory));
        out.extend(self.documents[global..].iter().map(document));
        out.extend(self.dirs.iter().skip(1).map(directory));
        out
    }
}

/// Build, as built in, for a configuration that disabled every agent.
fn fallback() -> Agent {
    agents::builtins(Path::new(""))
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!("there are built-in agents"))
}

/// The top of the git checkout `directory` is in.
pub(crate) fn project_root(directory: &Path) -> Option<PathBuf> {
    directory
        .ancestors()
        .find(|d| d.join(".git").exists())
        .map(Path::to_path_buf)
}

impl Server {
    /// Has the requests to `config`'s providers leave secrets out, where it
    /// says to.
    pub(crate) fn keep_secrets(&self, config: &mut Config) {
        let vault = config
            .hide_secrets
            .then(|| std::sync::Arc::clone(&self.secrets));
        for provider in &mut config.providers {
            provider.secrets.clone_from(&vault);
        }
    }

    /// `text` for a program that asks a model itself, without its secrets
    /// unless the person's configuration shows them.
    pub(crate) fn without_secrets<'t>(&self, text: &'t str) -> std::borrow::Cow<'t, str> {
        if self.global().0.hide_secrets {
            self.secrets.hidden(text)
        } else {
            text.into()
        }
    }

    /// The agents that aren't a project's: the plugins', then the person's.
    fn own_agents(&self, plugins: &[Loaded], config: &Config) -> Vec<(String, Value)> {
        let brought = plugins
            .iter()
            .flat_map(|plugin| plugin.agents.iter().cloned());
        let configured = config.agents.as_object().into_iter().flatten();
        brought
            .chain(configured.map(|(id, entry)| (id.clone(), entry.clone())))
            .chain(agents::in_folder(&self.config_dir))
            .collect()
    }

    /// The configuration as `directory` sees it.
    pub(crate) fn folder(&self, directory: &str) -> Folder {
        let workspace = Path::new(directory);
        let root = project_root(workspace);
        let mut documents = Vec::new();
        let (global, global_text) = self.global();
        let mut merged = global_text
            .clone()
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        if let (Some(path), Some(info)) = (&global.source, &global_text) {
            documents.push((path.clone(), info.clone()));
        }
        let mut project: Vec<PathBuf> = workspace
            .ancestors()
            .take_while(|d| root.as_deref().is_some_and(|r| d.starts_with(r)) || *d == workspace)
            .map(|d| d.join(harlo_engine::PROJECT_FOLDER))
            .filter(|d| d.is_dir())
            .collect();
        project.reverse();
        // The project's documents as written, and with what waits for the
        // person taken out.
        let mut own: Vec<(PathBuf, Value, Value)> = Vec::new();
        let mut held = crate::trust::Held::default();
        for file in project_config_files(workspace, root.as_deref()) {
            match read_config_document(&file) {
                Ok(mut info) => {
                    crate::trust::drop_providers(&mut info, &file);
                    let mut plain = info.clone();
                    held.take_from(&mut plain);
                    own.push((file, info, plain));
                }
                Err(e) => {
                    tracing::warn!(name: "config.project.unreadable", error = %e, "skipping a project config file");
                }
            }
        }
        for dir in &project {
            held.take_folder(dir);
        }
        let withheld = held
            .finish(root.as_deref().unwrap_or(workspace))
            .filter(|held| !self.trusted(&held.key));
        let mut rules = Vec::new();
        let mut entries = Vec::new();
        for (file, info, plain) in own {
            let mut laid = if withheld.is_some() {
                plain
            } else {
                info.clone()
            };
            let taken = crate::trust::take_layers(&mut laid);
            rules.extend(taken.rules);
            entries.extend(taken.agents);
            merge_config(&mut merged, &laid);
            documents.push((file, info));
        }
        let mut config = if documents.len() > usize::from(global.source.is_some()) {
            Config::from_value(&merged, global.source.clone())
        } else {
            global.clone()
        };
        // Providers come from the global file, whose keys stay there.
        if config.providers.is_empty() {
            config.providers.clone_from(&global.providers);
        }
        let (signed_in, chatgpt) = self.signed_in(&config.providers);
        config.providers.extend(signed_in);
        for provider in &mut config.providers {
            provider.system_first = config.cached_instructions;
        }
        // (What is sent of the person's secrets is theirs to say, never a
        // project's.)
        config.hide_secrets = global.hide_secrets;
        self.keep_secrets(&mut config);
        // What the plugins in use bring: their MCP servers, unless the
        // config names one the same, and their agents.
        let plugins = self.plugins_in_use();
        let mut servers = config.mcp.as_object().cloned().unwrap_or_default();
        for plugin in plugins.iter() {
            for (name, spec) in &plugin.mcp {
                servers.entry(name.clone()).or_insert_with(|| spec.clone());
            }
        }
        if !servers.is_empty() {
            config.mcp = Value::Object(servers);
        }
        // The agents: the plugins', the person's, then the project's, later
        // ones winning. A project's agents keep their instructions; the
        // rules that let them act unasked wait with the rest of what it
        // asks for.
        let found = self.own_agents(&plugins, &config);
        for dir in &project {
            for (id, mut entry) in agents::in_folder(dir) {
                if withheld.is_some() {
                    crate::trust::Held::default().take_agent(&id, &mut entry);
                }
                entries.push((id, entry));
            }
        }
        let agents = agents::with_entries(self.agents.clone(), found);
        let agents = agents::with_project_entries(agents, entries);
        let mut dirs = vec![self.config_dir.clone()];
        dirs.extend(project);
        Folder {
            config,
            rules,
            chatgpt,
            documents,
            dirs,
            plugins: plugins.iter().map(|plugin| plugin.root.clone()).collect(),
            agents,
            withheld,
        }
    }
}
