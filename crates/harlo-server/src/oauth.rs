//! Browser sign-ins: "Sign in with `ChatGPT`", `OpenAI`'s sign-in for
//! open-source apps, whose tokens let a `ChatGPT` plan pay for requests to
//! the Responses API; and "Sign in with `OpenRouter`", whose sign-in hands
//! back an ordinary `OpenRouter` key, kept as a key credential.
//!
//! The server listens on loopback for the browser's return; when the
//! browser is on another computer, the address it ended on is pasted
//! instead. The first sign-in registers this app and `OpenAI` gives it a
//! client ID, kept and used from then on. Access tokens last an hour: a
//! ticker refreshes them before they run out.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use harlo_engine::{ascending_id, now};
use serde_json::{Value, json};
use sha2::Digest as _;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::server::{Refusal, Server, lock};

/// A running turn follows token rotations, not account changes.
#[derive(Debug)]
pub(crate) struct SignIn {
    pub server: Arc<Server>,
    pub id: String,
}

impl harlo_engine::Access for SignIn {
    fn token(&self) -> futures_util::future::BoxFuture<'_, Option<String>> {
        Box::pin(async {
            let mut value = self.server.store.sign_in(&self.id).ok()?;
            if stale(&value) {
                // Shares the timer's lock and rechecks expiry under the lock.
                self.server.fresh_sign_ins().await;
                value = self.server.store.sign_in(&self.id).ok()?;
            }
            value["access"].as_str().map(str::to_owned)
        })
    }
}

/// The method's ID and label, as clients list it.
pub(crate) const CHATGPT: &str = "chatgpt-token-sharing";

/// What clients show for it.
pub(crate) const CHATGPT_LABEL: &str = "Sign in with ChatGPT";

/// The `OpenRouter` sign-in's method ID.
pub(crate) const OPENROUTER: &str = "openrouter-sign-in";

/// What clients show for it.
pub(crate) const OPENROUTER_LABEL: &str = "Sign in with OpenRouter";

/// The path `OpenRouter`'s sign-in comes back to.
const OPENROUTER_CALLBACK: &str = "/callback";

/// `OpenRouter`'s site, which signs in and trades the code for a key
/// (`HARLO_OPENROUTER_AUTH` names a stand-in, for tests).
fn openrouter() -> String {
    std::env::var("HARLO_OPENROUTER_AUTH")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .map_or_else(
            || "https://openrouter.ai".to_owned(),
            |u| u.trim_end_matches('/').to_owned(),
        )
}

/// `OpenAI`'s sign-in server (`HARLO_OPENAI_AUTH` names a stand-in, for
/// tests).
fn issuer() -> String {
    std::env::var("HARLO_OPENAI_AUTH")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .map_or_else(
            || "https://auth.openai.com".to_owned(),
            |u| u.trim_end_matches('/').to_owned(),
        )
}

/// Where the tokens are used.
const RESOURCE: &str = "https://api.openai.com/v1";

/// The client ID a first sign-in registers from.
const REGISTER: &str = "dynamic_agent_client";

/// The scopes asked for; the last lets the plan pay.
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

/// The scope without which the plan can't be used.
const DIRECT: &str = "chatgpt.tokens.use.direct";

/// The loopback port the browser comes back to (`HARLO_OAUTH_PORT` sets
/// another, for tests).
fn port() -> u16 {
    std::env::var("HARLO_OAUTH_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1455)
}

/// The path the browser comes back to.
const CALLBACK: &str = "/auth/callback";

/// How long an attempt waits for the browser.
const WAIT: Duration = Duration::from_mins(10);

/// How long before expiry a token is refreshed.
const MARGIN_MS: i64 = 5 * 60 * 1000;

/// How long a model request waits for a stale sign-in to be refreshed
/// before it goes out as it is.
///
/// A refresh takes a second or so. With no network it can hang for its
/// whole minute; the request would fail then anyway, and says why sooner.
const REFRESH_WAIT: Duration = Duration::from_secs(15);

/// The setting that keeps which models the `ChatGPT` plan may use.
///
/// It holds the sign-in's credential ID, when the list was asked for and
/// the models' IDs, so a sign-in to another account asks again.
pub(crate) const PLAN_MODELS: &str = "oauth/openai-plan-models";

/// How long a kept list of the plan's models is used before asking again.
///
/// `OpenAI` changes which models a plan may use when it adds or retires
/// one, a few times a year; asking four times a day finds a change the
/// same day and costs nothing a person notices.
const PLAN_MODELS_AGE_MS: i64 = 6 * 60 * 60 * 1000;

/// How long asking for the plan's models may take.
///
/// The list is small and comes in well under a second; a slow answer
/// waits for the next try, and the list kept meanwhile is used.
const PLAN_MODELS_WAIT: Duration = Duration::from_secs(20);

/// The model IDs in `OpenAI`'s answer to which models a `ChatGPT` plan may
/// use; none when it names none.
fn plan_models(answer: &Value) -> Option<Vec<String>> {
    let models: Vec<String> = answer["models"]
        .as_array()?
        .iter()
        .filter_map(|m| m["slug"].as_str())
        .filter(|slug| !slug.trim().is_empty())
        .map(str::to_owned)
        .collect();
    (!models.is_empty()).then_some(models)
}

/// Whether the credential `value` is a `ChatGPT` sign-in whose token has
/// run out or is about to.
fn stale(value: &Value) -> bool {
    value["type"] == "oauth"
        && value["methodID"] == CHATGPT
        && value["expires"]
            .as_i64()
            .is_none_or(|expires| expires <= now() + MARGIN_MS)
}

/// A browser sign-in under way.
pub(crate) struct Attempt {
    /// `pending`, `complete` or `failed`, and why it failed.
    status: (String, Option<String>),
    /// Takes a pasted address or code.
    pasted: mpsc::UnboundedSender<String>,
    /// Stops it.
    cancel: CancellationToken,
    created: i64,
}

/// What came back from the browser.
#[derive(Debug, PartialEq, Eq)]
enum Callback {
    /// The code, and the client ID issued on registration.
    Code(String, Option<String>),
    /// The person declined, with the reason given.
    Declined(String),
    /// For another attempt.
    Stale,
    /// Not the callback.
    Other,
}

/// Where a browser sign-in comes back, and what it connects.
#[derive(Debug, Clone)]
pub(crate) struct Return {
    /// The path of the address the browser comes back to.
    pub(crate) path: String,
    /// What the sign-in connects, as its last page names it.
    pub(crate) what: String,
}

/// Reads the callback address `url` for attempt `state`, which comes back
/// to `path`.
fn read_callback(url: &reqwest::Url, path: &str, state: &str) -> Callback {
    if url.path() != path {
        return Callback::Other;
    }
    let q = |k: &str| {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    // (Any page can send a browser here: only the sign-in's own state
    // makes it an answer, a refusal too.)
    if q("state").as_deref() != Some(state) {
        return Callback::Stale;
    }
    if let Some(err) = q("error") {
        return Callback::Declined(err);
    }
    match q("code") {
        Some(code) => Callback::Code(code, q("client_id").filter(|c| !c.is_empty())),
        None => Callback::Other,
    }
}

/// `n` random bytes, URL-safe.
fn random_token() -> String {
    let mut bytes = [0_u8; 32];
    let _ = getrandom::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The claims of a JSON web token, unchecked.
fn claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?).ok()
}

/// A page for the browser after its return.
fn page(ok: bool, text: &str) -> String {
    let title = if ok { "Signed in" } else { "Not signed in" };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Harlo</title>\
         <body style=\"font-family:sans-serif;padding:3em\"><h2>{title}</h2><p>{text}</p></body>"
    );
    let status = if ok { "200 OK" } else { "400 Bad Request" };
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Asks `OpenAI`'s token endpoint with `form`.
async fn token_request(form: &[(&str, &str)]) -> Result<Value, (String, String)> {
    let url = format!("{}/api/accounts/oauth/token", issuer());
    let response = reqwest::Client::new()
        .post(url)
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(
            reqwest::Url::parse_with_params("http://form.invalid/", form)
                .ok()
                .and_then(|u| u.query().map(str::to_owned))
                .unwrap_or_default(),
        )
        .timeout(Duration::from_mins(1))
        .send()
        .await
        .map_err(|e| {
            (
                String::new(),
                format!("Couldn't reach OpenAI's sign-in server: {e}"),
            )
        })?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    let code = body["error"]
        .as_str()
        .or_else(|| body["error"]["code"].as_str())
        .unwrap_or_default()
        .to_owned();
    Err((
        code,
        format!(
            "OpenAI's sign-in server refused ({}): {body}",
            status.as_u16()
        ),
    ))
}

/// The credential tokens `token` make for client `client`.
fn credential(token: &Value, client: &str, email: &str) -> Result<Value, String> {
    let text = |k: &str| {
        token[k]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("OpenAI's answer has no {k}."))
    };
    if !text("scope")?.split_whitespace().any(|s| s == DIRECT) {
        return Err(
            "Your ChatGPT plan's use wasn't granted: sign in again and allow it.".to_owned(),
        );
    }
    let seconds = token["expires_in"]
        .as_i64()
        .ok_or_else(|| "OpenAI's answer has no expiry.".to_owned())?;
    Ok(json!({
        "type": "oauth", "methodID": CHATGPT, "access": text("access_token")?,
        "refresh": text("refresh_token")?, "expires": now() + seconds * 1000,
        "metadata": { "clientID": client, "email": email },
    }))
}

/// Everything one sign-in needs to finish.
struct Flow {
    verifier: String,
    state: String,
    nonce: String,
    redirect: String,
    saved: Option<String>,
}

impl Server {
    /// This computer's ID for `OpenAI`, made once and kept.
    fn host_id(&self) -> String {
        if let Ok(Some(id)) = self.store.setting("oauth/openai-host") {
            return id;
        }
        let mut b = [0_u8; 16];
        let _ = getrandom::fill(&mut b);
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let h = hex::encode(b);
        let id = format!(
            "urn:uuid:{}-{}-{}-{}-{}",
            &h[0..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..32]
        );
        let _ = self.store.put_setting("oauth/openai-host", &id);
        id
    }

    /// Starts browser sign-in `method` to integration `id`.
    ///
    /// # Errors
    ///
    /// When there's no such method, or the port the browser comes back to
    /// is taken.
    pub(crate) async fn begin_oauth(
        self: &Arc<Self>,
        id: &str,
        method: &str,
    ) -> Result<Value, Refusal> {
        if id.starts_with(crate::mcp_auth::PREFIX) {
            return self.begin_mcp_oauth(id).await;
        }
        if id == "openrouter" && method == OPENROUTER {
            return self.begin_openrouter().await;
        }
        if id != "openai" || method != CHATGPT {
            return Err(Refusal::NotFound(format!(
                "Integration method not found: {method}"
            )));
        }
        let port = port();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|e| {
                Refusal::Bad(format!(
                    "Port {port} is in use ({e}): another sign-in is probably waiting there. \
                     Finish or cancel it and try again."
                ))
            })?;
        let saved = self.store.setting("oauth/openai-client").ok().flatten();
        let flow = Flow {
            verifier: random_token(),
            state: random_token(),
            nonce: random_token(),
            redirect: format!("http://127.0.0.1:{port}{CALLBACK}"),
            saved,
        };
        let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(flow.verifier.as_bytes()));
        let host = self.host_id();
        let mut params: Vec<(&str, &str)> = vec![
            ("client_id", flow.saved.as_deref().unwrap_or(REGISTER)),
            ("ext_agent_host_id", &host),
            ("response_type", "code"),
            ("redirect_uri", &flow.redirect),
            ("resource", RESOURCE),
            ("scope", SCOPE),
            ("state", &flow.state),
            ("nonce", &flow.nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        if flow.saved.is_none() {
            params.push(("agent_name_hint", "harlo"));
        }
        let url = reqwest::Url::parse_with_params(
            &format!("{}/api/accounts/authorize", issuer()),
            &params,
        )
        .map_err(|e| Refusal::Bad(e.to_string()))?;
        let back = Return {
            path: CALLBACK.to_owned(),
            what: "your ChatGPT plan".to_owned(),
        };
        let server = Arc::clone(self);
        let (attempt, created) = self.track(move |taken| async move {
            let (code, issued) = wait(&listener, taken, &flow.state, &back).await?;
            server.finish_sign_in(&flow, &code, issued).await
        });
        Ok(json!({
            "attemptID": attempt, "url": url.as_str(), "mode": "auto", "paste": true,
            "instructions": "Sign in in the browser. If it's on another computer, paste the \
                             address its last page ended on.",
            "time": { "created": created, "expires": created + 600_000 },
        }))
    }

    /// Starts the `OpenRouter` sign-in: the browser comes back to a free
    /// loopback port with a code, which `OpenRouter` trades for a key.
    ///
    /// # Errors
    ///
    /// When no loopback port can be opened.
    async fn begin_openrouter(self: &Arc<Self>) -> Result<Value, Refusal> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| Refusal::Bad(format!("Couldn't wait for the browser: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| Refusal::Bad(format!("Couldn't wait for the browser: {e}")))?
            .port();
        let verifier = random_token();
        let state = random_token();
        let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
        // OpenRouter takes localhost callbacks on any port.
        let callback = format!("http://localhost:{port}{OPENROUTER_CALLBACK}");
        let url = reqwest::Url::parse_with_params(
            &format!("{}/auth", openrouter()),
            &[
                ("callback_url", callback.as_str()),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("key_label", "Harlo"),
                ("state", &state),
            ],
        )
        .map_err(|e| Refusal::Bad(e.to_string()))?;
        let back = Return {
            path: OPENROUTER_CALLBACK.to_owned(),
            what: "OpenRouter".to_owned(),
        };
        let server = Arc::clone(self);
        let (attempt, created) = self.track(move |taken| async move {
            let (code, _) = wait(&listener, taken, &state, &back).await?;
            let key = openrouter_key(&code, &verifier).await?;
            server
                .store
                .put_credential(
                    "openrouter",
                    "OpenRouter",
                    &json!({ "type": "key", "key": key }),
                )
                .map_err(|e| e.to_string())?;
            server.integrations_changed();
            Ok(())
        });
        Ok(json!({
            "attemptID": attempt, "url": url.as_str(), "mode": "auto", "paste": true,
            "instructions": "Sign in in the browser. If it's on another computer, paste the \
                             address its last page ended on.",
            "time": { "created": created, "expires": created + 600_000 },
        }))
    }

    /// Trades the browser's code for tokens and keeps them.
    async fn finish_sign_in(
        &self,
        flow: &Flow,
        code: &str,
        issued: Option<String>,
    ) -> Result<(), String> {
        let client = issued.or_else(|| flow.saved.clone()).ok_or_else(|| {
            "OpenAI's answer didn't include this app's client ID; try again.".to_owned()
        })?;
        let token = token_request(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client),
            ("code", code),
            ("code_verifier", &flow.verifier),
            ("redirect_uri", &flow.redirect),
            ("resource", RESOURCE),
        ])
        .await
        .map_err(|(_, why)| why)?;
        // The ID token comes straight from the token endpoint over TLS, so
        // its signature isn't checked (OpenID Connect allows that here);
        // its nonce, audience and expiry are.
        let id = claims(token["id_token"].as_str().unwrap_or_default())
            .ok_or_else(|| "OpenAI's answer has no ID token.".to_owned())?;
        if id["nonce"].as_str() != Some(flow.nonce.as_str()) {
            return Err("The sign-in's nonce doesn't match: try again.".to_owned());
        }
        let ours = match &id["aud"] {
            Value::String(a) => a == &client,
            Value::Array(a) => a.iter().any(|v| v.as_str() == Some(client.as_str())),
            _ => false,
        };
        if !ours || id["exp"].as_i64().is_some_and(|e| e * 1000 < now()) {
            return Err(
                "The sign-in's ID token isn't for this app or has expired: try again.".to_owned(),
            );
        }
        let value = credential(&token, &client, id["email"].as_str().unwrap_or_default())?;
        let _ = self.store.put_setting("oauth/openai-client", &client);
        self.store
            .put_credential("openai", "ChatGPT", &value)
            .map_err(|e| e.to_string())?;
        self.integrations_changed();
        self.learn_plan_models(RESOURCE).await;
        Ok(())
    }

    /// The models the `ChatGPT` sign-in `sign_in` may use, as `OpenAI`
    /// last listed them; none when it hasn't been asked yet.
    pub(crate) fn plan_models(&self, sign_in: &str) -> Option<Vec<String>> {
        let kept: Value = serde_json::from_str(&self.store.setting(PLAN_MODELS).ok()??).ok()?;
        if kept["signIn"] != sign_in {
            return None;
        }
        serde_json::from_value(kept["models"].clone()).ok()
    }

    /// Asks `OpenAI` at `base` which models the `ChatGPT` sign-in's plan
    /// may use, unless the list kept is for this sign-in and recent.
    ///
    /// `OpenAI` lists for a plan the catalog's models, less those the plan
    /// refuses. A failed request keeps the list as it was.
    async fn learn_plan_models(&self, base: &str) {
        let Some((sign_in, access)) = self.store.credentials().ok().and_then(|all| {
            all.iter().find_map(|c| {
                let value = &c["value"];
                (value["type"] == "oauth" && value["methodID"] == CHATGPT).then(|| {
                    (
                        c["id"].as_str().unwrap_or_default().to_owned(),
                        value["access"].as_str().unwrap_or_default().to_owned(),
                    )
                })
            })
        }) else {
            return;
        };
        let kept: Option<Value> = self
            .store
            .setting(PLAN_MODELS)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok());
        let fresh = kept.as_ref().is_some_and(|kept| {
            kept["signIn"] == sign_in.as_str()
                && kept["at"]
                    .as_i64()
                    .is_some_and(|at| now() - at < PLAN_MODELS_AGE_MS)
        });
        if fresh {
            return;
        }
        // `client=codex` asks for the list a ChatGPT plan's sign-in may
        // use; without it the answer is empty.
        let answer = reqwest::Client::new()
            .get(format!(
                "{}/models?client=codex",
                base.trim_end_matches('/')
            ))
            .bearer_auth(&access)
            .timeout(PLAN_MODELS_WAIT)
            .send()
            .await
            .ok()
            .filter(|r| r.status().is_success());
        let Some(answer) = answer else {
            // Offline, or `OpenAI` busy: the next minute's tick asks again.
            tracing::debug!(name: "oauth.plan_models.failed", "trying again in a minute");
            return;
        };
        let Some(models) = answer
            .json::<Value>()
            .await
            .ok()
            .as_ref()
            .and_then(plan_models)
        else {
            tracing::debug!(name: "oauth.plan_models.empty", "trying again in a minute");
            return;
        };
        let changed = kept.is_none_or(|kept| {
            kept["signIn"] != sign_in.as_str() || kept["models"] != json!(models)
        });
        let next = json!({ "signIn": sign_in, "at": now(), "models": models });
        if self
            .store
            .put_setting(PLAN_MODELS, &next.to_string())
            .is_err()
        {
            tracing::warn!(name: "oauth.store.failed", "couldn't keep the plan's models");
            return;
        }
        if changed {
            tracing::info!(name: "oauth.plan_models", count = models.len(), "learned the ChatGPT plan's models");
            self.integrations_changed();
        }
    }

    /// Runs browser sign-in `run` as a new attempt, which ends when `run`
    /// does, is cancelled, or takes too long; returns the attempt's ID and
    /// when it began. `run` is handed what's pasted for it.
    pub(crate) fn track<F>(
        self: &Arc<Self>,
        run: impl FnOnce(mpsc::UnboundedReceiver<String>) -> F,
    ) -> (String, i64)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        let attempt = ascending_id("att");
        let (pasted, taken) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let created = now();
        lock(&self.attempts).insert(
            attempt.clone(),
            Attempt {
                status: ("pending".to_owned(), None),
                pasted,
                cancel: cancel.clone(),
                created,
            },
        );
        let running = run(taken);
        let (server, key) = (Arc::clone(self), attempt.clone());
        tokio::spawn(async move {
            let ended = tokio::select! {
                got = running => got,
                () = cancel.cancelled() => Err("The sign-in was cancelled.".to_owned()),
                () = tokio::time::sleep(WAIT) => Err("The sign-in took too long; start it again.".to_owned()),
            };
            if let Some(a) = lock(&server.attempts).get_mut(&key) {
                a.status = match ended {
                    Ok(()) => ("complete".to_owned(), None),
                    Err(why) => ("failed".to_owned(), Some(why)),
                };
            }
        });
        (attempt, created)
    }

    /// How sign-in attempt `attempt` stands.
    ///
    /// # Errors
    ///
    /// When there's no such attempt.
    pub(crate) fn oauth_status(&self, attempt: &str) -> Result<Value, Refusal> {
        let attempts = lock(&self.attempts);
        let a = attempts
            .get(attempt)
            .ok_or_else(|| Refusal::NotFound(format!("There's no sign-in attempt {attempt}.")))?;
        let mut status = json!({
            "status": a.status.0,
            "time": { "created": a.created, "expires": a.created + 600_000 },
        });
        if let Some(why) = &a.status.1 {
            status["message"] = json!(why);
        }
        Ok(status)
    }

    /// Hands attempt `attempt` the address the browser ended on, or its
    /// code.
    ///
    /// # Errors
    ///
    /// When there's no such attempt, or it's over.
    pub(crate) fn complete_oauth(&self, attempt: &str, code: &str) -> Result<(), Refusal> {
        let attempts = lock(&self.attempts);
        let a = attempts
            .get(attempt)
            .ok_or_else(|| Refusal::NotFound(format!("There's no sign-in attempt {attempt}.")))?;
        a.pasted
            .send(code.trim().to_owned())
            .map_err(|_over| Refusal::Bad("That sign-in is over.".to_owned()))
    }

    /// Cancels attempt `attempt`.
    pub(crate) fn cancel_oauth(&self, attempt: &str) {
        if let Some(a) = lock(&self.attempts).remove(attempt) {
            a.cancel.cancel();
        }
    }

    /// Refreshes a `ChatGPT` sign-in whose token has run out, before a
    /// model request is made with it.
    ///
    /// The timer refreshes tokens every minute, which leaves the request
    /// sent before its turn comes: right after the server starts, or after
    /// the computer wakes with no network yet. Waits [`REFRESH_WAIT`] at
    /// most; a refresh that takes longer goes on by itself.
    pub(crate) async fn fresh_sign_ins(self: &Arc<Self>) {
        let waiting = self
            .store
            .credentials()
            .is_ok_and(|all| all.iter().any(|c| stale(&c["value"])));
        if !waiting {
            return;
        }
        // (In a task of its own: a refresh cut short after `OpenAI` has
        // answered would lose the new refresh token, and the sign-in.)
        let server = Arc::clone(self);
        let refreshed = tokio::spawn(async move { server.refresh_tokens().await });
        let _ = tokio::time::timeout(REFRESH_WAIT, refreshed).await;
    }

    /// Refreshes the `ChatGPT` tokens about to run out; forgets a sign-in
    /// `OpenAI` ended.
    async fn refresh_tokens(&self) {
        // One at a time: whoever comes second finds the tokens fresh.
        let _one = self.refreshing.lock().await;
        let Ok(credentials) = self.store.credentials() else {
            return;
        };
        for c in credentials {
            let value = &c["value"];
            if !stale(value) {
                continue;
            }
            let client = value["metadata"]["clientID"].as_str().unwrap_or_default();
            let refreshed = token_request(&[
                ("grant_type", "refresh_token"),
                ("client_id", client),
                (
                    "refresh_token",
                    value["refresh"].as_str().unwrap_or_default(),
                ),
                ("resource", RESOURCE),
            ])
            .await;
            let email = value["metadata"]["email"].as_str().unwrap_or_default();
            let id = c["id"].as_str().unwrap_or_default();
            match refreshed.map(|t| credential(&t, client, email)) {
                Ok(Ok(next)) => {
                    match self.store.rotate_credential(id, &next) {
                        Ok(true) => {
                            tracing::info!(name: "oauth.rotated", "refreshed the ChatGPT sign-in");
                        }
                        Ok(false) => {} // The person signed out while waiting.
                        Err(_) => {
                            tracing::warn!(name: "oauth.store.failed", "couldn't keep the new ChatGPT sign-in");
                        }
                    }
                }
                Err((code, _))
                    if code.starts_with("invalid_")
                        || code.contains("expired")
                        || code.contains("reused") =>
                {
                    tracing::warn!(name: "oauth.ended", "OpenAI ended the ChatGPT sign-in");
                    let _ = self.store.delete_credential(id);
                    self.integrations_changed();
                }
                Ok(Err(_)) | Err(_) => {
                    // The token endpoint's error body may include credentials.
                    tracing::warn!(name: "oauth.refresh.failed", "trying again in a minute");
                }
            }
        }
    }

    /// Starts refreshing sign-in tokens every minute.
    pub fn start_refreshing(self: &Arc<Self>) {
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_mins(1));
            loop {
                every.tick().await;
                server.refresh_tokens().await;
                server.learn_plan_models(RESOURCE).await;
            }
        });
    }
}

/// Trades the code `OpenRouter`'s sign-in came back with for a key.
async fn openrouter_key(code: &str, verifier: &str) -> Result<String, String> {
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/auth/keys", openrouter()))
        .json(&json!({
            "code": code, "code_verifier": verifier, "code_challenge_method": "S256",
        }))
        .send()
        .await
        .map_err(|e| format!("Couldn't reach OpenRouter: {e}"))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let said = body["error"]["message"]
            .as_str()
            .or_else(|| body["error"].as_str())
            .map_or_else(|| status.to_string(), str::to_owned);
        return Err(format!("OpenRouter didn't hand over a key: {said}"));
    }
    body["key"]
        .as_str()
        .filter(|k| !k.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "OpenRouter's answer had no key.".to_owned())
}

/// The most of a request's first line that's read.
const LONGEST_LINE: u64 = 16 * 1024;

/// How long a connection has to say what it wants.
const TO_ASK: Duration = Duration::from_mins(1);

/// What the browser asks for on `socket`, once it says.
async fn asked_for(socket: tokio::net::TcpStream) -> Option<(tokio::net::TcpStream, String)> {
    let mut reader = BufReader::new(socket).take(LONGEST_LINE);
    let mut line = String::new();
    tokio::time::timeout(TO_ASK, reader.read_line(&mut line))
        .await
        .ok()?
        .ok()?;
    let target = line.split_whitespace().nth(1)?.to_owned();
    // The rest of the request is read too: closing a connection with some
    // of it unread can lose the answer.
    let mut reader = reader.into_inner();
    let _ = tokio::time::timeout(TO_ASK, async {
        let mut head = (&mut reader).take(LONGEST_LINE).lines();
        while let Ok(Some(line)) = head.next_line().await {
            if line.is_empty() {
                break;
            }
        }
    })
    .await;
    Some((reader.into_inner(), target))
}

/// Waits for the browser's return to `back` on `listener`, or a pasted
/// address on `pasted`; returns the code and any client ID issued.
pub(crate) async fn wait(
    listener: &tokio::net::TcpListener,
    mut pasted: mpsc::UnboundedReceiver<String>,
    state: &str,
    back: &Return,
) -> Result<(String, Option<String>), String> {
    // Connections still to say what they want: a browser opens some ahead
    // and sends nothing on them, which mustn't hold up the one that does.
    let mut opened = FuturesUnordered::new();
    loop {
        let (mut socket, target) = tokio::select! {
            got = listener.accept() => {
                if let Ok((socket, _)) = got {
                    opened.push(asked_for(socket));
                }
                continue;
            }
            Some(asked) = opened.next() => match asked {
                Some(asked) => asked,
                None => continue,
            },
            line = pasted.recv() => {
                let Some(line) = line else { std::future::pending::<()>().await; continue };
                // A bare code, as some pages show it, or the address.
                let parsed = reqwest::Url::parse(&line).map_or_else(
                    |_bare| Callback::Code(line.clone(), None),
                    |u| read_callback(&u, &back.path, state),
                );
                match parsed {
                    Callback::Code(code, issued) => return Ok((code, issued)),
                    Callback::Declined(why) => return Err(format!("The sign-in was declined ({why}).")),
                    Callback::Stale | Callback::Other => continue,
                }
            }
        };
        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else {
            continue;
        };
        match read_callback(&url, &back.path, state) {
            Callback::Other => {
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
            }
            Callback::Declined(why) => {
                let _ = socket
                    .write_all(
                        page(
                            false,
                            &format!(
                                "Harlo wasn't connected to {}. You can close this tab.",
                                back.what
                            ),
                        )
                        .as_bytes(),
                    )
                    .await;
                return Err(format!("The sign-in was declined ({why})."));
            }
            Callback::Stale => {
                let _ = socket
                    .write_all(
                        page(
                            false,
                            "This sign-in link is out of date. Start again from Harlo.",
                        )
                        .as_bytes(),
                    )
                    .await;
            }
            Callback::Code(code, issued) => {
                let _ = socket
                    .write_all(
                        page(
                            true,
                            &format!(
                                "Harlo is connected to {}. You can close this tab.",
                                back.what
                            ),
                        )
                        .as_bytes(),
                    )
                    .await;
                return Ok((code, issued));
            }
        }
    }
}

/// The attempts under way, by ID.
pub(crate) type Attempts = std::sync::Mutex<HashMap<String, Attempt>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callback_reads() {
        let u = |s: &str| reqwest::Url::parse(s).expect("URL");
        assert_eq!(
            read_callback(
                &u("http://127.0.0.1:1455/auth/callback?code=c1&state=s1&client_id=app_x"),
                CALLBACK,
                "s1"
            ),
            Callback::Code("c1".into(), Some("app_x".into()))
        );
        assert_eq!(
            read_callback(
                &u("http://localhost:1455/auth/callback?code=c1&state=old"),
                CALLBACK,
                "s1"
            ),
            Callback::Stale
        );
        assert_eq!(
            read_callback(
                &u("http://localhost:1455/auth/callback?error=access_denied&state=s1"),
                CALLBACK,
                "s1"
            ),
            Callback::Declined("access_denied".into())
        );
        // A page that isn't the sign-in's can't call it off.
        assert_eq!(
            read_callback(
                &u("http://localhost:1455/auth/callback?error=access_denied"),
                CALLBACK,
                "s1"
            ),
            Callback::Stale
        );
        assert_eq!(
            read_callback(&u("http://localhost:1455/favicon.ico"), CALLBACK, "s1"),
            Callback::Other
        );
    }

    #[tokio::test]
    async fn a_connection_that_says_nothing_holds_up_no_sign_in() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("its address");
        let (_pasted, lines) = mpsc::unbounded_channel();
        let back = Return {
            path: CALLBACK.to_owned(),
            what: "a test".to_owned(),
        };
        let browser = async {
            let _silent = tokio::net::TcpStream::connect(address)
                .await
                .expect("connected");
            let mut asking = tokio::net::TcpStream::connect(address)
                .await
                .expect("connected");
            // (In pieces, as a slow browser might.)
            for piece in [
                "GET /auth/callback?code=c1&st",
                "ate=s1 HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ] {
                asking.write_all(piece.as_bytes()).await.expect("sent");
                asking.flush().await.expect("sent");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let mut said = String::new();
            asking.read_to_string(&mut said).await.expect("an answer");
            said
        };
        let (got, said) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(wait(&listener, lines, "s1", &back), browser)
        })
        .await
        .expect("in time");
        assert_eq!(got, Ok(("c1".to_owned(), None)));
        assert!(said.starts_with("HTTP/1.1 200 OK"), "{said}");
    }

    #[test]
    fn tokens_need_the_plan_scope() {
        let token = json!({ "access_token": "a", "refresh_token": "r", "expires_in": 3600, "scope": "openid" });
        credential(&token, "app", "e").unwrap_err();
        let token = json!({ "access_token": "a", "refresh_token": "r", "expires_in": 3600, "scope": SCOPE });
        let kept = credential(&token, "app", "e").expect("kept");
        assert_eq!(
            (kept["access"].as_str(), kept["methodID"].as_str()),
            (Some("a"), Some(CHATGPT))
        );
    }

    /// A server with a `ChatGPT` sign-in, and the sign-in's credential ID.
    fn signed_in_server(scratch: &std::path::Path) -> (Arc<Server>, String) {
        let config = harlo_engine::Config::load(scratch).expect("no configuration");
        let server = Arc::new(Server::new(
            crate::Store::in_memory().expect("a store"),
            config,
            scratch,
            None,
            crate::PhoneHost::new(None, scratch.join("phone.json")),
            scratch.join("snapshot"),
            Vec::new(),
        ));
        let value = json!({
            "type": "oauth", "methodID": CHATGPT, "access": "plan-token",
            "refresh": "r", "expires": now() + 3_600_000, "metadata": {},
        });
        server
            .store
            .put_credential("openai", "ChatGPT", &value)
            .expect("kept");
        let id = server.store.credentials().expect("read")[0]["id"]
            .as_str()
            .expect("an ID")
            .to_owned();
        (server, id)
    }

    /// A stand-in for `OpenAI` that lists `models` for the plan's token
    /// and counts the requests.
    async fn plan_list(models: Value) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use axum::extract::{Query, State};
        use axum::http::HeaderMap;
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let app = axum::Router::new()
            .route(
                "/models",
                axum::routing::get(
                    |State((asked, models)): State<(
                        Arc<std::sync::atomic::AtomicUsize>,
                        Value,
                    )>,
                     Query(query): Query<HashMap<String, String>>,
                     headers: HeaderMap| async move {
                        asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let plan = query.get("client").map(String::as_str) == Some("codex")
                            && headers["authorization"] == "Bearer plan-token";
                        axum::Json(if plan {
                            models
                        } else {
                            json!({ "models": [] })
                        })
                    },
                ),
            )
            .with_state((Arc::clone(&asked), models));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        (base, asked)
    }

    #[test]
    fn the_plans_list_names_its_models() {
        let answer = json!({ "models": [
            { "slug": "gpt-6.2-sol", "visibility": "list" },
            { "slug": "gpt-5.6-terra", "visibility": "hide" },
            { "slug": " " },
            { "display_name": "no slug" },
        ] });
        assert_eq!(
            plan_models(&answer),
            Some(vec!["gpt-6.2-sol".to_owned(), "gpt-5.6-terra".to_owned()])
        );
        assert_eq!(plan_models(&json!({ "models": [] })), None);
        assert_eq!(plan_models(&json!({ "data": [] })), None);
    }

    #[tokio::test]
    async fn the_plans_models_are_asked_once_and_kept_for_the_sign_in() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let (server, id) = signed_in_server(scratch.path());
        assert_eq!(server.plan_models(&id), None);
        let (base, asked) =
            plan_list(json!({ "models": [{ "slug": "gpt-6.2-sol" }, { "slug": "gpt-6-luna" }] }))
                .await;
        server.learn_plan_models(&base).await;
        assert_eq!(
            server.plan_models(&id),
            Some(vec!["gpt-6.2-sol".to_owned(), "gpt-6-luna".to_owned()])
        );
        // Kept for a while: the next tick doesn't ask again.
        server.learn_plan_models(&base).await;
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Another sign-in's list isn't this one's.
        assert_eq!(server.plan_models("another"), None);
    }

    #[tokio::test]
    async fn a_failed_answer_keeps_the_list_as_it_was() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let (server, id) = signed_in_server(scratch.path());
        let old = json!({ "signIn": id, "at": 0, "models": ["gpt-6-luna"] });
        server
            .store
            .put_setting(PLAN_MODELS, &old.to_string())
            .expect("kept");
        let (base, asked) = plan_list(json!({ "models": [] })).await;
        server.learn_plan_models(&base).await;
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(server.plan_models(&id), Some(vec!["gpt-6-luna".to_owned()]));
        // Nobody answering at all keeps it too.
        server.learn_plan_models("http://127.0.0.1:9").await;
        assert_eq!(server.plan_models(&id), Some(vec!["gpt-6-luna".to_owned()]));
    }
}
