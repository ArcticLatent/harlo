//! Integrations and credentials: the providers in the model catalog, how
//! each signs in, and the keys and sign-ins the server keeps for every
//! client. A provider with a credential, or with its key in the server's
//! environment, can be used like one in the config.
//!
//! A key is checked before it's kept: the provider lists its models with
//! it. One the provider refuses isn't kept; one that can't be checked (the
//! provider is unreachable, or lists no models) is.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::Duration;

use harlo_engine::catalog::{Catalog, Entry, Wire};
use harlo_engine::{ProviderSpec, ascending_id, now};
use serde_json::{Map, Value, json};

use crate::server::{Refusal, Server, lock};
use crate::store::{Error, Store};

/// The integration for a Claude plan, signed in through Claude Code.
pub(crate) const CLAUDE_AGENT: &str = "claude-agent";

/// How often the catalog is fetched again.
const REFRESH: Duration = Duration::from_hours(24);

/// How long a key check waits for the provider. Listing models answers in
/// well under a second; a provider slower than this is taken as
/// unreachable, and the key is kept unchecked.
const CHECK_WAIT: Duration = Duration::from_secs(15);

/// What a provider said of a key.
#[derive(Debug, PartialEq, Eq)]
enum KeyCheck {
    /// It listed its models with it.
    Works,
    /// It refused it, saying why.
    Refused(String),
    /// It couldn't be asked, or its answer says nothing of the key.
    Unchecked,
}

/// Where `spec`'s key is checked: its API's model list, or the stand-in
/// `HARLO_KEY_CHECK_BASE` names (`<base>/<provider>`), for tests.
fn check_url(spec: &ProviderSpec) -> String {
    let base = std::env::var("HARLO_KEY_CHECK_BASE")
        .ok()
        .filter(|b| !b.trim().is_empty())
        .map_or_else(
            || spec.base_url.clone(),
            |b| format!("{}/{}", b.trim_end_matches('/'), spec.id),
        );
    format!("{base}/models")
}

/// Asks `spec`'s provider whether its key works, by listing its models
/// with it, sent the way the provider's API takes keys.
async fn check_key(spec: &ProviderSpec) -> KeyCheck {
    let Some(key) = &spec.api_key else {
        return KeyCheck::Unchecked;
    };
    let Ok(client) = reqwest::Client::builder().timeout(CHECK_WAIT).build() else {
        return KeyCheck::Unchecked;
    };
    let request = client.get(check_url(spec));
    let request = match spec.wire {
        Wire::Messages => request
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        Wire::Chat | Wire::Responses => request.bearer_auth(key),
        Wire::Unsupported(_) => return KeyCheck::Unchecked,
    };
    let response = match request.send().await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(name: "credential.check.unreachable", provider = %spec.id, error = %e, "couldn't check a key with {{provider}}");
            return KeyCheck::Unchecked;
        }
    };
    let status = response.status();
    if status.is_success() {
        return KeyCheck::Works;
    }
    if status != reqwest::StatusCode::UNAUTHORIZED && status != reqwest::StatusCode::FORBIDDEN {
        tracing::warn!(name: "credential.check.unanswered", provider = %spec.id, status = status.as_u16(), "{{provider}} answered a key check with {{status}}");
        return KeyCheck::Unchecked;
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    let said = [
        &body["error"]["message"],
        &body["error"],
        &body["message"],
        &body["detail"],
    ]
    .into_iter()
    .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
    .map_or_else(|| format!("it answered {status}"), str::to_owned);
    KeyCheck::Refused(said)
}

/// A credential as stored.
fn credential(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let value: String = row.get(4)?;
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "integrationID": row.get::<_, String>(1)?,
        "label": row.get::<_, String>(2)?,
        "active": row.get::<_, bool>(3)?,
        "value": serde_json::from_str::<Value>(&value).unwrap_or(Value::Null),
    }))
}

impl Store {
    /// Makes the credentials' table.
    pub(crate) fn make_credentials(conn: &rusqlite::Connection) -> Result<(), Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS credential (
                 id TEXT PRIMARY KEY, integration TEXT NOT NULL, label TEXT NOT NULL,
                 active INTEGER NOT NULL, value TEXT NOT NULL, created INTEGER NOT NULL);",
        )
    }

    /// The credentials, oldest first.
    ///
    /// # Errors
    ///
    /// Fails when the read fails.
    pub(crate) fn credentials(&self) -> Result<Vec<Value>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, integration, label, active, value FROM credential ORDER BY created, id",
        )?;
        stmt.query_map([], credential)?.collect()
    }

    /// Keeps `value` as integration `integration`'s credential, in place
    /// of any it had; returns its ID.
    ///
    /// # Errors
    ///
    /// Fails when the write fails.
    pub(crate) fn put_credential(
        &self,
        integration: &str,
        label: &str,
        value: &Value,
    ) -> Result<String, Error> {
        let id = ascending_id("cred");
        let conn = self.conn();
        // (Both or neither: a write that fails must not sign anyone out.)
        let both = conn.unchecked_transaction()?;
        both.execute(
            "DELETE FROM credential WHERE integration = ?1",
            [integration],
        )?;
        both.execute(
            "INSERT INTO credential (id, integration, label, active, value, created)
             VALUES (?1, ?2, ?3, 1, ?4, ?5)",
            rusqlite::params![id, integration, label, value.to_string(), now()],
        )?;
        both.commit()?;
        Ok(id)
    }

    /// Updates tokens without changing the sign-in's identity. Signing out or
    /// signing in again while refresh was in flight invalidates this write.
    pub(crate) fn rotate_credential(&self, id: &str, next: &Value) -> Result<bool, Error> {
        self.conn()
            .execute(
                "UPDATE credential SET value = ?1 WHERE id = ?2",
                rusqlite::params![next.to_string(), id],
            )
            .map(|changed| changed == 1)
    }

    /// Looks up just the sign-in bound to a running turn.
    pub(crate) fn sign_in(&self, id: &str) -> Result<Value, Error> {
        let value: String = self.conn().query_row(
            "SELECT value FROM credential WHERE id = ?1 AND active = 1",
            [id],
            |row| row.get(0),
        )?;
        Ok(serde_json::from_str(&value).unwrap_or(Value::Null))
    }

    /// Removes credential `id`; whether it was there.
    ///
    /// # Errors
    ///
    /// Fails when the write fails.
    pub(crate) fn delete_credential(&self, id: &str) -> Result<bool, Error> {
        Ok(self
            .conn()
            .execute("DELETE FROM credential WHERE id = ?1", [id])?
            > 0)
    }

    /// Renames credential `id`; whether it was there.
    ///
    /// # Errors
    ///
    /// Fails when the write fails.
    pub(crate) fn label_credential(&self, id: &str, label: &str) -> Result<bool, Error> {
        Ok(self.conn().execute(
            "UPDATE credential SET label = ?2 WHERE id = ?1",
            [id, label],
        )? > 0)
    }
}

/// An answer to a sign-in.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct KeySignIn {
    key: String,
    answer: Option<Map<String, Value>>,
    label: Option<String>,
}

/// A sign-in kept outside the server, such as a program's own.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct ExternalSignIn {
    #[serde(rename = "methodID")]
    method: String,
    label: Option<String>,
}

/// The methods `entry` signs in with.
fn methods(entry: &Entry) -> Vec<Value> {
    let (label, questions) = entry.questions();
    let mut key = json!({ "type": "key" });
    if let Some(label) = label {
        key["label"] = json!(label);
    }
    if !questions.is_empty() {
        key["form"] = questions
            .iter()
            .map(|q| {
                json!({
                    "key": q.key, "title": q.title, "required": true, "type": "string",
                    "placeholder": q.placeholder,
                })
            })
            .collect();
    }
    let mut out = vec![key];
    if !entry.env.is_empty() {
        out.push(json!({ "type": "env", "names": entry.env }));
    }
    out
}

/// The connection credential `credential` makes, as clients see it.
fn connection(credential: &Value) -> Value {
    json!({
        "type": "credential", "id": credential["id"], "label": credential["label"],
        "method": credential["value"]["type"],
    })
}

/// The first of `names` set in the server's environment, with its value.
pub(crate) fn from_env(names: &[String]) -> Option<(String, String)> {
    names.iter().find_map(|n| {
        std::env::var(n)
            .ok()
            .filter(|v| !v.is_empty())
            .map(|v| (n.clone(), v))
    })
}

impl Server {
    /// The model catalog as last read.
    pub(crate) fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(&lock(&self.catalog))
    }

    /// Where the fetched catalog is kept.
    fn catalog_file(&self) -> std::path::PathBuf {
        self.snapshots.with_file_name("models.json")
    }

    /// Reads the fetched catalog, when there's one, over the bundled one;
    /// then fetches it again every day.
    pub fn start_catalog(self: &Arc<Self>) {
        if let Ok(text) = std::fs::read_to_string(self.catalog_file())
            && let Ok(fetched) = Catalog::parse(&text)
        {
            *lock(&self.catalog) = Arc::new(fetched);
        }
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(REFRESH);
            loop {
                every.tick().await;
                server.fetch_catalog().await;
            }
        });
    }

    /// Fetches the catalog and keeps it, when it reads.
    async fn fetch_catalog(&self) {
        let got = async {
            let response = reqwest::Client::new()
                .get(harlo_engine::catalog::SOURCE)
                .timeout(Duration::from_mins(1))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            response.text().await.ok()
        }
        .await;
        let Some(text) = got else {
            tracing::info!(name: "catalog.fetch.failed", "keeping the model catalog as it was");
            return;
        };
        if let Ok(fetched) = Catalog::parse(&text) {
            let _ = std::fs::write(self.catalog_file(), &text);
            *lock(&self.catalog) = Arc::new(fetched);
        }
    }

    /// Integration `id`, as clients see it.
    ///
    /// # Errors
    ///
    /// When there's no such integration, or the store fails.
    pub(crate) fn integration(&self, id: &str) -> Result<Value, Refusal> {
        self.integrations()?
            .into_iter()
            .find(|i| i["id"] == id)
            .ok_or_else(|| Refusal::NotFound(format!("Integration not found: {id}")))
    }

    /// Every integration, as clients see them: the catalog's providers and
    /// Claude Agent, with how each signs in and its connections.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub(crate) fn integrations(&self) -> Result<Vec<Value>, Refusal> {
        let credentials = self.store.credentials()?;
        let connections = |id: &str, env: &[String]| -> Vec<Value> {
            let mut out: Vec<Value> = credentials
                .iter()
                .filter(|c| c["integrationID"] == id)
                .map(connection)
                .collect();
            if let Some((name, _)) = from_env(env) {
                out.push(json!({ "type": "env", "name": name }));
            }
            out
        };
        let mut list: Vec<Value> = self
            .catalog()
            .entries
            .iter()
            .map(|e| {
                let mut methods = methods(e);
                if e.id == "openai" {
                    methods.push(json!({
                        "id": crate::oauth::CHATGPT, "type": "oauth",
                        "label": crate::oauth::CHATGPT_LABEL,
                    }));
                }
                if e.id == "openrouter" {
                    methods.push(json!({
                        "id": crate::oauth::OPENROUTER, "type": "oauth",
                        "label": crate::oauth::OPENROUTER_LABEL,
                    }));
                }
                json!({
                    "id": e.id, "name": e.name, "methods": methods,
                    "connections": connections(&e.id, &e.env),
                })
            })
            .collect();
        // Providers the config adds, outside the catalog, sign in with a key.
        let catalog = self.catalog();
        let (global, _) = self.global();
        for p in global
            .providers
            .iter()
            .filter(|p| catalog.get(&p.id).is_none())
        {
            list.push(json!({
                "id": p.id, "name": p.name,
                "methods": [{ "type": "key", "label": "Manually enter API Key" }],
                "connections": connections(&p.id, &[]),
            }));
        }
        // The web search services sign in with a key.
        for (id, name, env) in harlo_engine::web::SERVICES {
            list.push(json!({
                "id": id, "name": name,
                "methods": [{ "type": "key" }, { "type": "env", "names": [env] }],
                "connections": connections(id, &[(*env).to_owned()]),
            }));
        }
        list.extend(self.mcp_integrations(|id| connections(id, &[])));
        list.push(json!({
            "id": CLAUDE_AGENT, "name": "Claude Agent",
            "methods": [{
                "id": "claude-login", "type": "external",
                "label": "Claude Code login (claude auth login)",
            }],
            "connections": connections(CLAUDE_AGENT, &[]),
        }));
        list.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Ok(list)
    }

    /// Signs integration `id` in with a key and the answers its form needs,
    /// once the provider hasn't refused the key.
    ///
    /// # Errors
    ///
    /// When there's no such integration, a required answer is missing, the
    /// provider refuses the key, or the store fails.
    pub(crate) async fn connect_key(&self, id: &str, sign_in: KeySignIn) -> Result<(), Refusal> {
        let catalog = self.catalog();
        let Some(entry) = catalog.get(id) else {
            // A provider the config adds, or a search service, keeps its
            // key as typed.
            let (global, _) = self.global();
            let name = global
                .provider(id)
                .map(|p| p.name.clone())
                .or_else(|| {
                    harlo_engine::web::SERVICES
                        .iter()
                        .find(|(s, ..)| *s == id)
                        .map(|(_, name, _)| (*name).to_owned())
                })
                .ok_or_else(|| Refusal::NotFound(format!("Integration not found: {id}")))?;
            let value = json!({ "type": "key", "key": sign_in.key });
            let label = sign_in.label.unwrap_or(name);
            self.store.put_credential(id, &label, &value)?;
            self.integrations_changed();
            return Ok(());
        };
        let answers = sign_in.answer.unwrap_or_default();
        for question in entry.questions().1 {
            if answers
                .get(question.key)
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(Refusal::Bad(format!(
                    "Missing required form field: {}",
                    question.key
                )));
            }
        }
        if let Some(spec) = entry.provider(Some(sign_in.key.clone()), &answers)
            && let KeyCheck::Refused(why) = check_key(&spec).await
        {
            return Err(Refusal::Bad(format!(
                "{} refused this key: {why}",
                entry.name
            )));
        }
        let value = json!({ "type": "key", "key": sign_in.key, "metadata": answers });
        let label = sign_in.label.unwrap_or_else(|| entry.name.clone());
        self.store.put_credential(id, &label, &value)?;
        self.integrations_changed();
        Ok(())
    }

    /// Connects integration `id` through a sign-in kept outside the
    /// server.
    ///
    /// # Errors
    ///
    /// When there's no such integration or method, or the store fails.
    pub(crate) fn connect_external(
        self: &Arc<Self>,
        id: &str,
        sign_in: ExternalSignIn,
    ) -> Result<(), Refusal> {
        if id != CLAUDE_AGENT {
            return Err(Refusal::NotFound(format!("Integration not found: {id}")));
        }
        if sign_in.method != "claude-login" {
            return Err(Refusal::NotFound(format!(
                "Integration method not found: {}",
                sign_in.method
            )));
        }
        let value = json!({ "type": "external", "methodID": sign_in.method });
        let label = sign_in.label.unwrap_or_else(|| "Claude Agent".to_owned());
        self.store.put_credential(id, &label, &value)?;
        self.integrations_changed();
        self.refresh_claude();
        Ok(())
    }

    /// Removes credential `id`.
    ///
    /// # Errors
    ///
    /// When there's no such credential, or the store fails.
    pub(crate) fn remove_credential(&self, id: &str) -> Result<(), Refusal> {
        let integration = self
            .store
            .credentials()?
            .into_iter()
            .find(|c| c["id"] == id)
            .and_then(|c| c["integrationID"].as_str().map(str::to_owned));
        if !self.store.delete_credential(id)? {
            return Err(Refusal::NotFound(format!("There's no credential {id}.")));
        }
        self.integrations_changed();
        // A remote MCP server signed out connects again, without the sign-in.
        if let Some(integration) = integration.filter(|i| i.starts_with(crate::mcp_auth::PREFIX)) {
            for (name, spec) in self.mcp_specs() {
                if crate::mcp_auth::integration_id(&spec).as_deref() == Some(integration.as_str()) {
                    self.mcp_signed_in(&name);
                }
            }
        }
        Ok(())
    }

    /// Renames credential `id`.
    ///
    /// # Errors
    ///
    /// When there's no such credential, or the store fails.
    pub(crate) fn label_credential(&self, id: &str, label: &str) -> Result<(), Refusal> {
        if !self.store.label_credential(id, label)? {
            return Err(Refusal::NotFound(format!("There's no credential {id}.")));
        }
        self.integrations_changed();
        Ok(())
    }

    /// Tells clients the integrations and providers changed.
    pub(crate) fn integrations_changed(&self) {
        self.usage_changed();
        self.emit("integration.updated", json!({}), None, None);
        self.emit("provider.updated", json!({}), None, None);
    }

    /// The catalog providers signed in with a credential or a key in the
    /// environment and the model servers running on this computer, that
    /// `configured` doesn't already have.
    /// The optional ID binds only a catalog-provided `ChatGPT` sign-in,
    /// never a configured server or an API key with the same provider name.
    pub(crate) fn signed_in(
        &self,
        configured: &[ProviderSpec],
    ) -> (Vec<ProviderSpec>, Option<String>) {
        let mut chatgpt = None;
        let catalog = self.catalog();
        let credentials = self.store.credentials().unwrap_or_default();
        let mut out: Vec<ProviderSpec> = catalog
            .entries
            .iter()
            .filter(|e| !configured.iter().any(|p| p.id == e.id))
            .filter_map(|e| {
                let kept = credentials.iter().find(|c| {
                    c["integrationID"] == e.id
                        && matches!(c["value"]["type"].as_str(), Some("key" | "oauth"))
                });
                if let Some(c) = kept {
                    let value = &c["value"];
                    if e.id == "openai"
                        && value["methodID"] == crate::oauth::CHATGPT
                        && value["type"] == "oauth"
                    {
                        chatgpt = c["id"].as_str().map(str::to_owned);
                    }
                    let key = value["key"].as_str().or_else(|| value["access"].as_str());
                    let mut provider = e.provider(
                        key.map(str::to_owned),
                        value["metadata"].as_object().unwrap_or(&Map::new()),
                    )?;
                    // A ChatGPT plan may use only some of OpenAI's models;
                    // the others are refused, so they aren't offered.
                    if e.id == "openai"
                        && let Some(sign_in) = &chatgpt
                        && let Some(allowed) = self.plan_models(sign_in)
                    {
                        only_plan_models(&mut provider, &allowed);
                    }
                    Some(provider)
                } else {
                    let (_, key) = from_env(&e.env)?;
                    e.provider(Some(key), &Map::new())
                }
            })
            .collect();
        out.extend(self.claude_provider());
        // The model servers running on this computer.
        let local = self.local_providers(configured);
        out.retain(|p| !local.iter().any(|l| l.id == p.id));
        if local.iter().any(|l| l.id == "openai") {
            chatgpt = None;
        }
        out.extend(local);
        (out, chatgpt)
    }

    /// The global configuration with the providers the person signed in to.
    ///
    /// The configuration file names only the providers written in it; one
    /// signed in to in Settings is kept as a credential instead.
    pub(crate) fn with_sign_ins(&self) -> harlo_engine::Config {
        let (mut global, _) = self.global();
        let (signed_in, _) = self.signed_in(&global.providers);
        global.providers.extend(signed_in);
        self.keep_secrets(&mut global);
        global
    }
}

/// Keeps of `provider`'s models those in `allowed`.
///
/// A list that names none of them is ignored: an answer that broke would
/// otherwise leave the provider with no models at all.
fn only_plan_models(provider: &mut ProviderSpec, allowed: &[String]) {
    if provider.models.iter().any(|m| allowed.contains(&m.id)) {
        provider.models.retain(|m| allowed.contains(&m.id));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use serde_json::Value;

    use crate::{PhoneHost, Server, Store};

    /// What is written with no session, such as a commit message, can use
    /// a provider the person signed in to and never wrote in the config.
    #[test]
    fn a_signed_in_providers_model_resolves_with_no_folder() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let config = harlo_engine::Config::load(scratch.path()).expect("no configuration");
        let server = Arc::new(Server::new(
            Store::in_memory().expect("a store"),
            config,
            scratch.path(),
            None,
            PhoneHost::new(None, scratch.path().join("phone.json")),
            scratch.path().join("snapshot"),
            Vec::new(),
        ));
        assert!(server.with_sign_ins().provider("302ai").is_none());

        let value = json!({ "type": "key", "key": "sk-scratch" });
        server
            .store
            .put_credential("302ai", "302.AI", &value)
            .expect("kept");
        let config = server.with_sign_ins();
        let provider = config.provider("302ai").expect("signed in");
        let model = harlo_engine::ModelRef {
            provider: "302ai".to_owned(),
            model: provider.models.first().expect("a model").id.clone(),
            variant: None,
        };
        assert!(config.resolve(&model).is_some());
        // The file alone doesn't know it, which is what refused the model.
        assert!(server.global().0.resolve(&model).is_none());
        // With no model named there is one to write with.
        assert!(config.default_model().is_some());
    }

    /// Signed in with a `ChatGPT` plan, only the models `OpenAI` lists for
    /// the plan are offered; the plan refuses the others.
    #[test]
    fn a_chatgpt_plan_offers_only_its_models() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let config = harlo_engine::Config::load(scratch.path()).expect("no configuration");
        let server = Arc::new(Server::new(
            Store::in_memory().expect("a store"),
            config,
            scratch.path(),
            None,
            PhoneHost::new(None, scratch.path().join("phone.json")),
            scratch.path().join("snapshot"),
            Vec::new(),
        ));
        let value = json!({
            "type": "oauth", "methodID": crate::oauth::CHATGPT, "access": "a",
            "refresh": "r", "expires": harlo_engine::now() + 3_600_000, "metadata": {},
        });
        server
            .store
            .put_credential("openai", "ChatGPT", &value)
            .expect("kept");
        let id = server.store.credentials().expect("read")[0]["id"]
            .as_str()
            .expect("an ID")
            .to_owned();
        let ids = |server: &Server| -> Vec<String> {
            let config = server.with_sign_ins();
            let provider = config.provider("openai").expect("signed in");
            provider.models.iter().map(|m| m.id.clone()).collect()
        };
        let all = ids(&server);
        assert!(all.len() > 2, "the catalog lists OpenAI's models");
        let keep = |list: Value| {
            server
                .store
                .put_setting(crate::oauth::PLAN_MODELS, &list.to_string())
                .expect("kept");
        };

        keep(json!({ "signIn": id, "at": 0, "models": [all[1], "not-in-the-catalog"] }));
        assert_eq!(ids(&server), vec![all[1].clone()]);
        let refused = harlo_engine::ModelRef {
            provider: "openai".to_owned(),
            model: all[0].clone(),
            variant: None,
        };
        assert!(server.with_sign_ins().resolve(&refused).is_none());

        // A list kept for another sign-in, or naming none of the catalog's
        // models, changes nothing.
        keep(json!({ "signIn": "another", "at": 0, "models": [all[1]] }));
        assert_eq!(ids(&server), all);
        keep(json!({ "signIn": id, "at": 0, "models": ["not-in-the-catalog"] }));
        assert_eq!(ids(&server), all);
    }
}
