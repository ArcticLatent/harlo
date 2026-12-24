//! The HTTP client for one server.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_util::{Stream, StreamExt, TryStreamExt};
use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Value, json};
use sse_stream::SseByteStream;

use crate::catalog::{Agent, Command, FileMatch, McpResource, Model, Skill};
use crate::prompt::Prompt;
use crate::settings::{Integration, McpServer, Provider, Stats, WebSearch};
use crate::setup::Setup;
use crate::types::{
    Answer, Delivery, FileDiff, Form, Goal, History, InboxItem, Message, ModelRef, Permission,
    PermissionReply, Project, ProjectChange, Revert, Rule, ServerInfo, Session, SessionContext,
};
use crate::wire as g;
use crate::{Endpoint, Error, Event};

/// The user name sent with the server password. The server checks only
/// the password.
const USER: &str = "harlo";

/// Messages asked for per page when loading a whole session.
///
/// Large enough that most sessions load in one or two requests; the server caps
/// the page size on its side anyway.
const PAGE: &str = "200";

/// How long a read waits for the server to load a folder's models.
///
/// The server loads a folder's providers and models in the background the
/// first time it's asked about the folder, and answers with empty lists
/// until they're in; that takes a second or two. A server with really no
/// models waits this long on each read, so it stays short.
const CATALOG_WAIT: std::time::Duration = std::time::Duration::from_secs(6);

/// The pause between reads while the server loads a folder's models.
const CATALOG_POLL: std::time::Duration = std::time::Duration::from_millis(150);

/// Something the server streams, such as a video: its address, and the
/// `Authorization` header to fetch it with.
#[derive(Clone, PartialEq, Eq)]
pub struct Streamed {
    /// Its address.
    pub url: String,
    /// The `Authorization` header's value, when the server has a password.
    pub authorization: Option<String>,
}

impl std::fmt::Debug for Streamed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Streamed")
            .field("url", &self.url)
            .field("signed_in", &self.authorization.is_some())
            .finish()
    }
}

/// A piece of something the server streams: some of its bytes, how many
/// it has in all, and what kind of file it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The bytes read.
    pub bytes: Vec<u8>,
    /// How many bytes it has in all, when the server says.
    pub total: Option<u64>,
    /// Its media type, when the server says.
    pub mime: Option<String>,
}

/// A file read up to a limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRead {
    /// All of its bytes.
    Whole(Vec<u8>),
    /// It holds more than the limit: this many bytes, when the server says.
    /// The rest wasn't downloaded.
    TooLarge(Option<u64>),
}

/// Whether `url` names this computer itself.
fn on_this_computer(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    // (An IPv6 address comes in brackets.)
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// A client for one server.
///
/// Cheap to clone: clones share one connection pool. It never starts, stops or
/// reconfigures the server; dropping it only closes connections.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    endpoint: Endpoint,
}

impl Client {
    /// Creates a client for `endpoint`.
    #[must_use]
    pub fn new(endpoint: Endpoint) -> Self {
        // A proxy set for the internet can't reach a server on this
        // computer, nor the end of a tunnel on it.
        let http = if on_this_computer(endpoint.url()) {
            (reqwest::Client::builder().no_proxy().build()).unwrap_or_default()
        } else {
            reqwest::Client::new()
        };
        Self { http, endpoint }
    }

    /// Returns the server this client talks to.
    #[must_use]
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let builder = self
            .http
            .request(method, format!("{}{path}", self.endpoint.url()));
        self.authorized(builder)
    }

    /// The server's address with `parts` as its path.
    pub(crate) fn address(&self, parts: &[&str]) -> Result<reqwest::Url, Error> {
        let mut url = reqwest::Url::parse(self.endpoint.url())
            .map_err(|e| Error::other(format!("server address: {e}")))?;
        url.path_segments_mut()
            .map_err(|()| Error::other("the server address can't take a path"))?
            .pop_if_empty()
            .extend(parts);
        Ok(url)
    }

    /// `url` on the server, with what to sign in to it with.
    pub(crate) fn streamed(&self, url: reqwest::Url) -> crate::Streamed {
        crate::Streamed {
            url: url.into(),
            authorization: self.basic_auth(),
        }
    }

    /// Reads at most `most` bytes of `streamed` from byte `from` on, for
    /// one that can't fetch it itself, such as a phone.
    ///
    /// # Errors
    ///
    /// Fails when `streamed` isn't on this server (its sign-in never leaves
    /// for another), when `most` is 0, or when the server can't be reached
    /// or refuses.
    pub async fn piece(&self, streamed: &Streamed, from: u64, most: u64) -> Result<Piece, Error> {
        let url = reqwest::Url::parse(&streamed.url)
            .map_err(|e| Error::other(format!("address: {e}")))?;
        if url.origin() != self.address(&[])?.origin() {
            return Err(Error::other("That isn't on this server."));
        }
        let last = from
            .checked_add(
                most.checked_sub(1)
                    .ok_or_else(|| Error::other("No bytes asked for."))?,
            )
            .ok_or_else(|| Error::other("That's past any file's end."))?;
        let request = self
            .authorized(self.http.get(url))
            .header(reqwest::header::RANGE, format!("bytes={from}-{last}"));
        let response = Self::send(request).await?;
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let mime = header(reqwest::header::CONTENT_TYPE);
        // "bytes 0-99/1234": the whole is after the slash.
        let ranged = header(reqwest::header::CONTENT_RANGE);
        let partial = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let length = response.content_length();
        // A server that sends it all is heard only as far as the piece goes.
        let wanted = if partial {
            most
        } else {
            last.saturating_add(1)
        };
        let (mut bytes, ended) = Self::up_to(response, wanted).await?;
        let total = if partial {
            ranged.and_then(|r| r.rsplit_once('/').and_then(|(_, t)| t.parse().ok()))
        } else {
            // A server that sent it all: the piece asked for is cut from it.
            let all = length.or_else(|| ended.then(|| u64::try_from(bytes.len()).ok()).flatten());
            let start = usize::try_from(from).unwrap_or(usize::MAX).min(bytes.len());
            let end = usize::try_from(last.saturating_add(1))
                .unwrap_or(usize::MAX)
                .min(bytes.len());
            bytes = bytes
                .get(start..end)
                .map(<[u8]>::to_vec)
                .unwrap_or_default();
            all
        };
        Ok(Piece { bytes, total, mime })
    }

    /// The `Authorization` header's value, when the server has a password.
    pub(crate) fn basic_auth(&self) -> Option<String> {
        use base64::Engine as _;
        let password = self.endpoint.password()?;
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{password}"));
        Some(format!("Basic {token}"))
    }

    pub(crate) fn authorized(&self, builder: RequestBuilder) -> RequestBuilder {
        match self.endpoint.password() {
            Some(password) => builder.basic_auth(USER, Some(password)),
            None => builder,
        }
    }

    pub(crate) async fn send(builder: RequestBuilder) -> Result<Response, Error> {
        let response = builder.send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = response.text().await.unwrap_or_default();
        Err(Error::status(status.as_u16(), &body))
    }

    /// At most `most` bytes of a body, and whether that's all of it.
    ///
    /// The connection closes on the rest.
    async fn up_to(mut response: Response, most: u64) -> Result<(Vec<u8>, bool), Error> {
        let most = usize::try_from(most).unwrap_or(usize::MAX);
        // The length is the server's word: room is made for it only as far
        // as the limit goes.
        let length = response.content_length().unwrap_or_default();
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        let mut bytes = Vec::with_capacity(length.min(most));
        while let Some(chunk) = response.chunk().await? {
            let room = most - bytes.len();
            if chunk.len() > room {
                bytes.extend_from_slice(&chunk[..room]);
                return Ok((bytes, false));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((bytes, true))
    }

    pub(crate) async fn json(builder: RequestBuilder) -> Result<Value, Error> {
        let text = Self::send(builder).await?.text().await?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Returns the server's version and addresses.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or rejects the password.
    pub async fn info(&self) -> Result<ServerInfo, Error> {
        let v = Self::json(self.request(Method::GET, "/api/info")).await?;
        // Harlo's own server says so among its capabilities.
        let harlo = v["capabilities"]["server"] == "harlo";
        let unattended = v["capabilities"]["unattended"].as_bool() == Some(true);
        let home = v["paths"]["home"]
            .as_str()
            .filter(|home| !home.is_empty())
            .map(str::to_owned);
        let mut info: ServerInfo = serde_json::from_value::<g::ServerInfo>(v)?.into();
        info.home = home;
        info.unattended = unattended;
        if harlo {
            "Harlo".clone_into(&mut info.name);
        }
        Ok(info)
    }

    /// Lists sessions, newest first, optionally only those in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or answers with an error.
    pub async fn sessions(&self, directory: Option<&str>) -> Result<Vec<Session>, Error> {
        let mut req = self
            .request(Method::GET, "/api/session")
            .query(&[("order", "desc")]);
        if let Some(dir) = directory {
            req = req.query(&[("directory", dir)]);
        }
        let v = Self::json(req).await?;
        decode_list(&v["data"], |item| {
            Ok(serde_json::from_value::<g::SessionInfo>(item.clone())?.into())
        })
    }

    /// Lists every top-level session that isn't archived, newest first.
    ///
    /// Subagent sessions are left out. Follows the server's pages until the
    /// list ends, so one call returns them all.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or answers with an error.
    pub async fn root_sessions(&self) -> Result<Vec<Session>, Error> {
        self.sessions_under("null").await
    }

    /// Lists the sessions `parent_id` handed work to, newest first.
    ///
    /// These are its subagents' child sessions. Follows the server's pages
    /// until the list ends.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or answers with an error.
    pub async fn child_sessions(&self, parent_id: &str) -> Result<Vec<Session>, Error> {
        self.sessions_under(parent_id).await
    }

    /// Lists the unarchived sessions whose parent is `parent`, or `null` for
    /// top-level ones, page after page.
    async fn sessions_under(&self, parent: &str) -> Result<Vec<Session>, Error> {
        let mut sessions = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut req = self.request(Method::GET, "/api/session").query(&[
                ("parentID", parent),
                ("archived", "false"),
                ("limit", PAGE),
            ]);
            req = match &cursor {
                Some(c) => req.query(&[("cursor", c.as_str())]),
                None => req.query(&[("order", "desc")]),
            };
            let v = Self::json(req).await?;
            let page = decode_list(&v["data"], |item| {
                Ok(serde_json::from_value::<g::SessionInfo>(item.clone())?.into())
            })?;
            let full = page.len() >= PAGE.parse().unwrap_or(usize::MAX);
            sessions.extend(page);
            cursor = v["cursor"]["next"].as_str().map(str::to_owned);
            if !full || cursor.is_none() {
                return Ok(sessions);
            }
        }
    }

    /// Lists the top-level sessions whose titles contain `query`, ignoring
    /// case, newest first, at most `limit` of them.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or answers with an error.
    pub async fn search_sessions(&self, query: &str, limit: usize) -> Result<Vec<Session>, Error> {
        let limit = limit.to_string();
        let req = self.request(Method::GET, "/api/session").query(&[
            ("search", query),
            ("parentID", "null"),
            ("order", "desc"),
            ("limit", limit.as_str()),
        ]);
        let v = Self::json(req).await?;
        decode_list(&v["data"], |item| {
            Ok(serde_json::from_value::<g::SessionInfo>(item.clone())?.into())
        })
    }

    /// Lists the projects the server knows, archived ones left out.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or answers with an error.
    pub async fn projects(&self) -> Result<Vec<Project>, Error> {
        let v = Self::json(self.request(Method::GET, "/api/project")).await?;
        decode_list(&v, |item| {
            Ok(serde_json::from_value::<g::Project>(item.clone())?.into())
        })
    }

    /// Lists a project's folders: its main checkout and its worktrees.
    ///
    /// # Errors
    ///
    /// Fails when the project doesn't exist or the server can't be reached.
    pub async fn worktrees(&self, project_id: &str) -> Result<Vec<String>, Error> {
        let req = self
            .request(Method::GET, "/api/worktree")
            .query(&[("projectID", project_id)]);
        let v = Self::json(req).await?;
        decode_list(&v, |item| {
            Ok(
                serde_json::from_value::<g::WorktreeDirectory>(item.clone())?
                    .directory
                    .to_string(),
            )
        })
    }

    /// Changes a project's name, colour, icon or worktree command, for
    /// every client of the server.
    ///
    /// # Errors
    ///
    /// Fails when the project doesn't exist, the change isn't valid, or the
    /// server can't be reached.
    pub async fn update_project(
        &self,
        project_id: &str,
        change: &ProjectChange,
    ) -> Result<Project, Error> {
        let req = self
            .request(Method::PATCH, &format!("/api/project/{project_id}"))
            .json(&change.json());
        let v = Self::json(req).await?;
        Ok(serde_json::from_value::<g::Project>(v)?.into())
    }

    /// Makes a worktree of a project, named `name` on a new branch, or
    /// checking out `branch` when given, and runs the project's worktree
    /// command in it. Returns its folder.
    ///
    /// # Errors
    ///
    /// Fails when git can't make it (a name or branch already in use, say),
    /// or the server can't be reached.
    pub async fn create_worktree(
        &self,
        project_id: &str,
        name: Option<&str>,
        branch: Option<&str>,
    ) -> Result<String, Error> {
        let mut body = json!({ "projectID": project_id });
        if let Some(name) = name {
            body["name"] = name.into();
        }
        if let Some(branch) = branch {
            body["branch"] = branch.into();
        }
        let v = Self::json(self.request(Method::POST, "/api/worktree").json(&body)).await?;
        Ok(serde_json::from_value::<g::WorktreeInfo>(v)?
            .directory
            .to_string())
    }

    /// Removes a project's worktree folder. Without `force`, a worktree with
    /// changes stays, and the error says so ([`Error::needs_force`]).
    ///
    /// # Errors
    ///
    /// Fails when it has changes and `force` is off, it isn't one of the
    /// project's worktrees, or the server can't be reached.
    pub async fn remove_worktree(
        &self,
        project_id: &str,
        directory: &str,
        force: bool,
    ) -> Result<(), Error> {
        let body = json!({ "projectID": project_id, "directory": directory, "force": force });
        Self::send(self.request(Method::DELETE, "/api/worktree").json(&body)).await?;
        Ok(())
    }

    /// Archives a session, or restores it with `archived` off. Archived
    /// sessions stay on the server, out of the lists.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn set_archived(&self, session_id: &str, archived: bool) -> Result<(), Error> {
        Self::send(
            self.request(Method::PATCH, &format!("/api/session/{session_id}"))
                .json(&json!({ "archived": archived })),
        )
        .await?;
        Ok(())
    }

    /// Names a session, for every client of the server.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn set_title(&self, session_id: &str, title: &str) -> Result<(), Error> {
        Self::send(
            self.request(Method::PATCH, &format!("/api/session/{session_id}"))
                .json(&json!({ "title": title })),
        )
        .await?;
        Ok(())
    }

    /// Returns one session.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn session(&self, session_id: &str) -> Result<Session, Error> {
        let v =
            Self::json(self.request(Method::GET, &format!("/api/session/{session_id}"))).await?;
        Ok(serde_json::from_value::<g::SessionInfo>(v["data"].clone())?.into())
    }

    /// Creates a session working in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server rejects the folder or can't be reached.
    pub async fn create_session(&self, directory: &str) -> Result<Session, Error> {
        let body = json!({ "location": { "directory": directory } });
        let v = Self::json(self.request(Method::POST, "/api/session").json(&body)).await?;
        Ok(serde_json::from_value::<g::SessionInfo>(v["data"].clone())?.into())
    }

    /// Sends a prompt, with its attachments, skills and named subagents.
    ///
    /// Sending a prompt with the same [`Prompt::id`] again stores the message
    /// once, so a retry after a lost answer is safe.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist, an attachment can't be read (an
    /// image that doesn't decode, a missing file), or the server can't be reached.
    pub async fn prompt(&self, session_id: &str, prompt: &Prompt) -> Result<(), Error> {
        self.post(&format!("/api/session/{session_id}/prompt"), &prompt.json())
            .await
    }

    /// Runs a slash command, such as `review`, with the text typed after it.
    ///
    /// # Errors
    ///
    /// Fails when the command doesn't exist or the server can't be reached.
    pub async fn run_command(
        &self,
        session_id: &str,
        name: &str,
        text: &str,
        delivery: Delivery,
    ) -> Result<(), Error> {
        let body = json!({ "name": name, "text": text, "delivery": delivery.as_str() });
        self.post(&format!("/api/session/{session_id}/command"), &body)
            .await
    }

    /// Asks the server to compact the session: summarize it to free up context.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn compact(&self, session_id: &str) -> Result<(), Error> {
        self.post(&format!("/api/session/{session_id}/compact"), &json!({}))
            .await
    }

    /// Writes text from `prompt` alone with `model`, or the server's
    /// default model: one generation, with no tools and no session.
    ///
    /// The API marks this call experimental.
    ///
    /// # Errors
    ///
    /// Fails when the model can't answer or the server can't be reached.
    pub async fn generate_text(
        &self,
        prompt: &str,
        model: Option<&ModelRef>,
    ) -> Result<String, Error> {
        let mut body = json!({ "prompt": prompt });
        if let Some(model) = model {
            body["model"] = Self::model_reference(model);
        }
        // A model the server hasn't loaded yet isn't found; it's in soon.
        let started = std::time::Instant::now();
        loop {
            let sent = Self::json(
                self.request(Method::POST, "/api/experimental/generate/text")
                    .json(&body),
            )
            .await;
            match sent {
                Err(e)
                    if e.tag() == Some("ModelNotFoundError")
                        && started.elapsed() < CATALOG_WAIT =>
                {
                    tokio::time::sleep(CATALOG_POLL).await;
                }
                sent => {
                    return Ok(sent?["data"]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned());
                }
            }
        }
    }

    /// Answers `prompt` from session `session_id`'s context, leaving its
    /// history as it was.
    ///
    /// The server counts the tokens and cost toward the session's totals.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist, the model fails, or the
    /// server can't be reached.
    pub async fn ask_aside(&self, session_id: &str, prompt: &str) -> Result<String, Error> {
        let path = format!("/api/session/{session_id}/generate");
        let v = Self::json(
            self.request(Method::POST, &path)
                .json(&json!({ "prompt": prompt })),
        )
        .await?;
        Ok(v["data"]["text"].as_str().unwrap_or_default().to_owned())
    }

    /// Session `session_id`'s goal, set with the `/goal` command, if it has
    /// one.
    ///
    /// `directory` is the session's folder.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn goal(&self, session_id: &str, directory: &str) -> Result<Option<Goal>, Error> {
        let read = Self::json(
            self.request(Method::POST, "/api/rpc/goal/get")
                .query(&[("location[directory]", directory)])
                .json(&json!({ "input": { "sessionID": session_id } })),
        )
        .await?;
        Ok(Goal::from_json(&read["output"]))
    }

    /// A model as the API's requests name it.
    fn model_reference(model: &ModelRef) -> Value {
        let mut reference = json!({ "id": model.id, "providerID": model.provider_id });
        if let Some(variant) = &model.variant {
            reference["variant"] = json!(variant);
        }
        reference
    }

    /// Chooses the model, and its reasoning level, for the session's next steps.
    ///
    /// # Errors
    ///
    /// Fails when the model doesn't exist or the server can't be reached.
    pub async fn set_model(&self, session_id: &str, model: &ModelRef) -> Result<(), Error> {
        self.post(
            &format!("/api/session/{session_id}/model"),
            &json!({ "model": Self::model_reference(model) }),
        )
        .await
    }

    /// Chooses the agent that runs the session's next steps.
    ///
    /// # Errors
    ///
    /// Fails when the agent doesn't exist or the server can't be reached.
    pub async fn set_agent(&self, session_id: &str, agent: &str) -> Result<(), Error> {
        self.post(
            &format!("/api/session/{session_id}/agent"),
            &json!({ "agent": agent }),
        )
        .await
    }

    /// Replaces the session's own permission rules, which apply after its agent's.
    ///
    /// An empty list leaves the agent's rules alone.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn set_permissions(&self, session_id: &str, rules: &[Rule]) -> Result<(), Error> {
        let rules: Vec<Value> = rules.iter().map(Rule::json).collect();
        Self::send(
            self.request(Method::PATCH, &format!("/api/session/{session_id}"))
                .json(&json!({ "permissions": rules })),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn post(&self, path: &str, body: &Value) -> Result<(), Error> {
        Self::send(self.request(Method::POST, path).json(body)).await?;
        Ok(())
    }

    /// Lists the models available in `directory`, enabled ones only.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn models(&self, directory: &str) -> Result<Vec<Model>, Error> {
        let v = self.loaded("/api/model", directory).await?;
        Ok(each(&v, Model::from_json))
    }

    /// Reads the list at `path` in `directory`, waiting up to
    /// [`CATALOG_WAIT`] while the server is still loading the folder's models
    /// and answers with nothing.
    async fn loaded(&self, path: &str, directory: &str) -> Result<Value, Error> {
        let started = std::time::Instant::now();
        loop {
            let v = self.list(path, directory, &[]).await?;
            let empty = v.is_null() || v.as_array().is_some_and(Vec::is_empty);
            if !empty || started.elapsed() >= CATALOG_WAIT {
                return Ok(v);
            }
            tokio::time::sleep(CATALOG_POLL).await;
        }
    }

    /// Returns the model new sessions in `directory` use, if one is configured.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn default_model(&self, directory: &str) -> Result<Option<Model>, Error> {
        let v = self.loaded("/api/model/default", directory).await?;
        Ok(Model::from_json(&v))
    }

    /// Lists the agents in `directory`, hidden ones left out.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn agents(&self, directory: &str) -> Result<Vec<Agent>, Error> {
        let v = self.list("/api/agent", directory, &[]).await?;
        Ok(each(&v, Agent::from_json))
    }

    /// Lists the slash commands in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn commands(&self, directory: &str) -> Result<Vec<Command>, Error> {
        let v = self.list("/api/command", directory, &[]).await?;
        Ok(each(&v, Command::from_json))
    }

    /// Reads how `directory`'s configuration sets up commands and tools.
    ///
    /// The command files it names are read from disk, so this sees them
    /// when the server runs on this machine, as the shared server does.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn setup(&self, directory: &str) -> Result<Setup, Error> {
        let req = self
            .request(Method::GET, "/api/config")
            .query(&[("location[directory]", directory)]);
        let entries = Self::json(req).await?;
        tokio::task::spawn_blocking(move || Setup::from_entries(&entries))
            .await
            .map_err(|e| Error::other(format!("reading command files: {e}")))
    }

    /// Lists the model providers `directory` can use, by name.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn providers(&self, directory: &str) -> Result<Vec<Provider>, Error> {
        let v = self.loaded("/api/provider", directory).await?;
        Ok(each(&v, Provider::from_json))
    }

    /// Lists the web search services `directory` can use.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn web_search(&self, directory: &str) -> Result<Vec<WebSearch>, Error> {
        let v = self.list("/api/websearch/provider", directory, &[]).await?;
        Ok(each(&v, WebSearch::from_json))
    }

    /// Returns the web search service the config names for `directory`
    /// (`websearch.provider`): an ID, `random`, or `None` when no config sets
    /// one and the first search asks.
    ///
    /// The config comes as documents from lowest to highest priority, so the
    /// last one that sets it wins.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn web_search_choice(&self, directory: &str) -> Result<Option<String>, Error> {
        // A bare list of documents, not wrapped in `data`.
        let req = self
            .request(Method::GET, "/api/config")
            .query(&[("location[directory]", directory)]);
        let v = Self::json(req).await?;
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["info"]["websearch"]["provider"].as_str())
            .next_back()
            .map(str::to_owned))
    }

    /// Lists the MCP servers `directory` connects to, and how each stands.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn mcp_servers(&self, directory: &str) -> Result<Vec<McpServer>, Error> {
        let v = self.list("/api/mcp", directory, &[]).await?;
        Ok(each(&v, McpServer::from_json))
    }

    /// Connects MCP server `name` as seen from `directory`, without changing
    /// the config.
    ///
    /// # Errors
    ///
    /// Fails when the server doesn't know it or can't be reached.
    pub async fn connect_mcp(&self, directory: &str, name: &str) -> Result<(), Error> {
        self.mcp_step(directory, name, "connect").await
    }

    /// Disconnects MCP server `name` as seen from `directory` until it's
    /// connected again or the server restarts, without changing the config.
    ///
    /// # Errors
    ///
    /// Fails when the server doesn't know it or can't be reached.
    pub async fn disconnect_mcp(&self, directory: &str, name: &str) -> Result<(), Error> {
        self.mcp_step(directory, name, "disconnect").await
    }

    /// Sends `step` (`connect` or `disconnect`) for MCP server `name`.
    async fn mcp_step(&self, directory: &str, name: &str, step: &str) -> Result<(), Error> {
        let path = format!("/api/experimental/mcp/{}/{step}", segment(name));
        let req = self
            .request(Method::POST, &path)
            .query(&[("location[directory]", directory)]);
        Self::send(req).await?;
        Ok(())
    }

    /// Returns the integration `id` and its connections, or `None` when
    /// this server has no such integration.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn integration(&self, id: &str) -> Result<Option<Integration>, Error> {
        let path = format!("/api/integration/{id}");
        match Self::json(self.request(Method::GET, &path)).await {
            Ok(mut v) => Ok(Integration::from_json(&v["data"].take())),
            Err(error) if error.http_status() == Some(404) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Connects the server to integration `id` with credentials kept
    /// outside the server, such as a program's own sign-in, by the method
    /// `method` the integration lists.
    ///
    /// The connection applies to every client of the server.
    ///
    /// # Errors
    ///
    /// Fails when the server has no such integration or method, or can't
    /// be reached.
    pub async fn connect_external(&self, id: &str, method: &str) -> Result<(), Error> {
        let path = format!("/api/integration/{id}/connect/external");
        self.post(&path, &json!({ "methodID": method })).await
    }

    /// Removes the stored credential `id`, disconnecting its integration
    /// for every client of the server.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn remove_credential(&self, id: &str) -> Result<(), Error> {
        let path = format!("/api/credential/{id}");
        Self::send(self.request(Method::DELETE, &path)).await?;
        Ok(())
    }

    /// Returns usage across every session since `from`, in milliseconds
    /// since the Unix epoch, or since the first session.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or can't count.
    pub async fn stats(&self, from: Option<u64>) -> Result<Stats, Error> {
        let mut req = self.request(Method::GET, "/api/experimental/session/stats");
        if let Some(from) = from {
            req = req.query(&[("from", from.to_string())]);
        }
        let v = Self::json(req).await?;
        Ok(Stats::from_json(&v["data"]))
    }

    /// Lists the skills in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn skills(&self, directory: &str) -> Result<Vec<Skill>, Error> {
        let v = self.list("/api/skill", directory, &[]).await?;
        Ok(each(&v, Skill::from_json))
    }

    /// Lists the resources MCP servers offer in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn mcp_resources(&self, directory: &str) -> Result<Vec<McpResource>, Error> {
        let v = self.list("/api/mcp/resource", directory, &[]).await?;
        Ok(each(&v["resources"], McpResource::from_json))
    }

    /// Finds files and folders in `directory` whose path matches `query`, best first.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn find_files(
        &self,
        directory: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<FileMatch>, Error> {
        let limit = limit.to_string();
        let v = self
            .list(
                "/api/fs/find",
                directory,
                &[("query", query), ("limit", &limit)],
            )
            .await?;
        Ok(each(&v, FileMatch::from_json))
    }

    /// Lists a folder's direct children: `path` relative to `directory`,
    /// or `directory` itself when `path` is empty.
    ///
    /// Entry paths are relative to `directory`, folders without a trailing `/`.
    ///
    /// # Errors
    ///
    /// Fails when the folder doesn't exist or the server can't be reached.
    pub async fn list_dir(&self, directory: &str, path: &str) -> Result<Vec<FileMatch>, Error> {
        let query: &[(&str, &str)] = if path.is_empty() {
            &[]
        } else {
            &[("path", path)]
        };
        let v = self.list("/api/fs/list", directory, query).await?;
        // The server ends folder paths with "/"; the entry says it's a folder.
        Ok(each(&v, FileMatch::from_json)
            .into_iter()
            .map(|mut entry| {
                let trimmed = entry.path.trim_end_matches('/').len();
                entry.path.truncate(trimmed);
                entry
            })
            .collect())
    }

    /// Reads a file, `path` relative to `directory`, of at most `most` bytes.
    ///
    /// A larger one isn't downloaded: the read stops at the length the
    /// server declares, or at the limit when it declares none or a wrong one.
    ///
    /// # Errors
    ///
    /// Fails when the file doesn't exist, lies outside `directory`, or the
    /// server can't be reached.
    pub async fn read_file(
        &self,
        directory: &str,
        path: &str,
        most: usize,
    ) -> Result<FileRead, Error> {
        let mut url = reqwest::Url::parse(self.endpoint.url())
            .map_err(|e| Error::other(format!("server address: {e}")))?;
        url.path_segments_mut()
            .map_err(|()| Error::other("the server address can't take a path"))?
            .pop_if_empty()
            .extend(["api", "fs", "read"])
            .extend(path.split('/').filter(|part| !part.is_empty()));
        let req = self
            .authorized(self.http.get(url))
            .query(&[("location[directory]", directory)]);
        let most = u64::try_from(most).unwrap_or(u64::MAX);
        let response = Self::send(req).await?;
        let length = response.content_length();
        if length.is_some_and(|n| n > most) {
            return Ok(FileRead::TooLarge(length));
        }
        Ok(match Self::up_to(response, most).await? {
            (bytes, true) => FileRead::Whole(bytes),
            (_, false) => FileRead::TooLarge(None),
        })
    }

    /// Writes `content` to a file, `path` relative to `directory`, creating
    /// its folders as needed.
    ///
    /// # Errors
    ///
    /// Fails when the file can't be written or the server can't be reached.
    pub async fn write_file(
        &self,
        directory: &str,
        path: &str,
        content: Vec<u8>,
    ) -> Result<(), Error> {
        let req = self.file_upload(Method::POST, directory, path, content);
        Self::send(req).await.map(drop)
    }

    /// Saves a file only if its previous text still matches `expected`.
    ///
    /// `None` requires a missing file; `Some("")` requires an empty one.
    /// Returns `true` on save and `false` on conflict, including deletion.
    /// The server compares exact bytes, including line endings.
    ///
    /// # Errors
    ///
    /// Fails if the server can't check or write the file, doesn't support
    /// checked saves, or can't be reached. Never retries an unchecked write.
    pub async fn write_file_checked(
        &self,
        directory: &str,
        path: &str,
        content: Vec<u8>,
        expected: Option<&str>,
    ) -> Result<bool, Error> {
        use sha2::Digest as _;

        let expected = expected.map_or_else(
            || "missing".to_owned(),
            |text| hex::encode(sha2::Sha256::digest(text.as_bytes())),
        );
        // An older server would ignore a new parameter on POST and overwrite
        // the file. It can't mistake PUT for an unconditional save.
        let req = self
            .file_upload(Method::PUT, directory, path, content)
            .query(&[("expected", expected)]);
        match Self::send(req).await {
            Ok(_) => Ok(true),
            Err(error) if error.http_status() == Some(409) => Ok(false),
            Err(error) if matches!(error.http_status(), Some(404 | 405 | 501)) => {
                Err(Error::other(
                    "This server can't check for file changes. Update Harlo's server before saving.",
                ))
            }
            Err(error) => Err(error),
        }
    }

    fn file_upload(
        &self,
        method: Method,
        directory: &str,
        path: &str,
        content: Vec<u8>,
    ) -> RequestBuilder {
        self.request(method, "/api/experimental/fs/write")
            .query(&[("location[directory]", directory), ("path", path)])
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(content)
    }

    /// Asks the server to report changes to a file as [`EventKind::FileChanged`](crate::EventKind::FileChanged).
    ///
    /// Pair each call with a call to [`Self::unwatch_file`].
    ///
    /// # Errors
    ///
    /// Fails when the file doesn't exist or the server can't be reached.
    pub async fn watch_file(&self, directory: &str, path: &str) -> Result<(), Error> {
        let req = self
            .request(Method::POST, "/api/experimental/fs/watch")
            .query(&[("location[directory]", directory)])
            .json(&json!({ "path": path }));
        Self::send(req).await.map(drop)
    }

    /// Stops reporting changes to a file this client watched.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn unwatch_file(&self, directory: &str, path: &str) -> Result<(), Error> {
        let req = self
            .request(Method::DELETE, "/api/experimental/fs/watch")
            .query(&[("location[directory]", directory)])
            .json(&json!({ "path": path }));
        Self::send(req).await.map(drop)
    }

    /// Register, renew or release one editor's watch across connections.
    ///
    /// # Errors
    ///
    /// Fails if the server rejects the path or cannot be reached.
    pub async fn set_editor_watch(
        &self,
        directory: &str,
        path: &str,
        editor: &str,
        enabled: bool,
    ) -> Result<(), Error> {
        let method = if enabled {
            Method::POST
        } else {
            Method::DELETE
        };
        let req = self
            .request(method, "/api/experimental/fs/watch")
            .query(&[("location[directory]", directory)])
            .json(&json!({ "path": path, "editor": editor }));
        Self::send(req).await.map(drop)
    }

    /// GETs a folder-scoped list and returns its `data`.
    async fn list(
        &self,
        path: &str,
        directory: &str,
        query: &[(&str, &str)],
    ) -> Result<Value, Error> {
        let req = self
            .request(Method::GET, path)
            .query(&[("location[directory]", directory)])
            .query(query);
        let mut v = Self::json(req).await?;
        Ok(v["data"].take())
    }

    /// Returns a session's whole timeline, oldest first.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist, the server can't be reached, or a
    /// message Harlo shows doesn't match the pinned schema.
    pub async fn messages(&self, session_id: &str) -> Result<Vec<Message>, Error> {
        let path = format!("/api/session/{session_id}/message");
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut req = self.request(Method::GET, &path).query(&[("limit", PAGE)]);
            req = match &cursor {
                Some(c) => req.query(&[("cursor", c.as_str())]),
                None => req.query(&[("order", "asc")]),
            };
            let v = Self::json(req).await?;
            let page = v["data"].as_array().cloned().unwrap_or_default();
            if page.is_empty() {
                break;
            }
            for item in page {
                out.push(Message::from_json(item)?);
            }
            match v["cursor"]["next"].as_str() {
                Some(next) if Some(next) != cursor.as_deref() => cursor = Some(next.to_owned()),
                _ => break,
            }
        }
        Ok(out)
    }

    /// Returns the end of a session's timeline: its newest `count`
    /// messages, or all of them when it has fewer.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist, the server can't be reached, or a
    /// message Harlo shows doesn't match the pinned schema.
    pub async fn recent_messages(&self, session_id: &str, count: usize) -> Result<History, Error> {
        self.history(session_id, None, count).await
    }

    /// Returns the `count` messages before those a [`History`] holds, from
    /// where its `earlier` says they start.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist, the server can't be reached, or a
    /// message Harlo shows doesn't match the pinned schema.
    pub async fn earlier_messages(
        &self,
        session_id: &str,
        earlier: &str,
        count: usize,
    ) -> Result<History, Error> {
        self.history(session_id, Some(earlier.to_owned()), count)
            .await
    }

    /// Reads `count` messages back from the end, or from `cursor`.
    async fn history(
        &self,
        session_id: &str,
        mut cursor: Option<String>,
        count: usize,
    ) -> Result<History, Error> {
        let path = format!("/api/session/{session_id}/message");
        let mut newest_first = Vec::new();
        let mut earlier_prompts = Vec::new();
        let mut took = HashMap::new();
        loop {
            // (The server may give fewer than asked for at a time.)
            let left = count.saturating_sub(newest_first.len()).max(1).to_string();
            let mut req = self
                .request(Method::GET, &path)
                .query(&[("limit", left.as_str())]);
            req = match &cursor {
                Some(c) => req.query(&[("cursor", c.as_str())]),
                None => req.query(&[("order", "desc"), ("prompts", "true")]),
            };
            let mut v = Self::json(req).await?;
            if cursor.is_none() && v["prompts"].is_array() {
                earlier_prompts = serde_json::from_value(v["prompts"].take())?;
            }
            let page = v["data"].as_array().cloned().unwrap_or_default();
            cursor = v["cursor"]["next"]
                .as_str()
                .filter(|_| !page.is_empty())
                .map(str::to_owned);
            for item in page {
                if item["type"] == "assistant"
                    && let Some(spent) = crate::types::step_took(&item)
                    && let Some(id) = item["id"].as_str()
                {
                    took.insert(id.to_owned(), spent);
                }
                newest_first.push(Message::from_json(item)?);
            }
            if cursor.is_none() || newest_first.len() >= count {
                break;
            }
        }
        newest_first.reverse();
        Ok(History {
            messages: newest_first,
            earlier: cursor,
            earlier_prompts,
            took,
        })
    }

    /// Returns the IDs of sessions that are working right now.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn active(&self) -> Result<Vec<String>, Error> {
        let v = Self::json(self.request(Method::GET, "/api/session/active")).await?;
        Ok(v["data"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default())
    }

    /// Returns a session's pending approvals.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn permissions(&self, session_id: &str) -> Result<Vec<Permission>, Error> {
        let v = Self::json(self.request(
            Method::GET,
            &format!("/api/session/{session_id}/permission"),
        ))
        .await?;
        decode_list(&v["data"], |item| {
            Ok(serde_json::from_value::<g::PermissionRequest>(item.clone())?.into())
        })
    }

    /// Answers an approval request, optionally telling the agent why.
    ///
    /// A `message` with [`PermissionReply::Reject`] tells the agent what to
    /// do instead.
    ///
    /// # Errors
    ///
    /// When another client answered first, the error's
    /// [`is_settled`](Error::is_settled) is true: drop the request, don't retry.
    pub async fn reply_permission(
        &self,
        session_id: &str,
        request_id: &str,
        reply: PermissionReply,
        message: Option<&str>,
    ) -> Result<(), Error> {
        let path = format!("/api/session/{session_id}/permission/{request_id}/reply");
        let mut body = json!({ "decision": reply.as_str() });
        if let Some(message) = message {
            body["message"] = Value::from(message);
        }
        Self::send(self.request(Method::POST, &path).json(&body)).await?;
        Ok(())
    }

    /// Returns a session's pending questions.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn forms(&self, session_id: &str) -> Result<Vec<Form>, Error> {
        let v = Self::json(self.request(Method::GET, &format!("/api/session/{session_id}/form")))
            .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| a.iter().map(Form::from_json).collect())
            .unwrap_or_default())
    }

    /// Returns pending questions for every session working in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn forms_in(&self, directory: &str) -> Result<Vec<Form>, Error> {
        let req = self
            .request(Method::GET, "/api/form")
            .query(&[("location[directory]", directory)]);
        let v = Self::json(req).await?;
        Ok(v["data"]
            .as_array()
            .map(|a| a.iter().map(Form::from_json).collect())
            .unwrap_or_default())
    }

    /// Answers a question with each field's answer, by field key.
    ///
    /// # Errors
    ///
    /// When another client answered first, the error's
    /// [`is_settled`](Error::is_settled) is true: drop the question, don't retry.
    pub async fn reply_form(
        &self,
        session_id: &str,
        form_id: &str,
        answers: &[(String, Answer)],
    ) -> Result<(), Error> {
        let path = format!("/api/session/{session_id}/form/{form_id}/reply");
        let answer: serde_json::Map<String, Value> = answers
            .iter()
            .map(|(key, answer)| (key.clone(), answer.json()))
            .collect();
        Self::send(
            self.request(Method::POST, &path)
                .json(&json!({ "answer": answer })),
        )
        .await?;
        Ok(())
    }

    /// Dismisses a question without answering it.
    ///
    /// # Errors
    ///
    /// When another client answered first, the error's
    /// [`is_settled`](Error::is_settled) is true: drop the question, don't retry.
    pub async fn cancel_form(&self, session_id: &str, form_id: &str) -> Result<(), Error> {
        Self::send(self.request(
            Method::DELETE,
            &format!("/api/session/{session_id}/form/{form_id}"),
        ))
        .await?;
        Ok(())
    }

    /// Returns work waiting in a session's inbox, in delivery order.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn inbox(&self, session_id: &str) -> Result<Vec<InboxItem>, Error> {
        let v = Self::json(self.request(Method::GET, &format!("/api/session/{session_id}/inbox")))
            .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| a.iter().map(InboxItem::from_json).collect())
            .unwrap_or_default())
    }

    /// Changes how a waiting prompt is delivered: now, into the running turn
    /// ([`Delivery::Steer`]), or after it ([`Delivery::Queue`]).
    ///
    /// # Errors
    ///
    /// Fails when the item was already delivered or the server can't be reached.
    pub async fn set_delivery(
        &self,
        session_id: &str,
        item_id: &str,
        delivery: Delivery,
    ) -> Result<(), Error> {
        Self::send(
            self.request(
                Method::PATCH,
                &format!("/api/session/{session_id}/inbox/{item_id}"),
            )
            .json(&json!({ "delivery": delivery.as_str() })),
        )
        .await?;
        Ok(())
    }

    /// Removes a waiting item from a session's inbox.
    ///
    /// Removing an item that is already gone succeeds.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn cancel_inbox(&self, session_id: &str, item_id: &str) -> Result<(), Error> {
        Self::send(self.request(
            Method::DELETE,
            &format!("/api/session/{session_id}/inbox/{item_id}"),
        ))
        .await?;
        Ok(())
    }

    /// Returns the files the session's agent changed, as diffs.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn diff(&self, session_id: &str) -> Result<Vec<FileDiff>, Error> {
        let v = Self::json(self.request(Method::GET, &format!("/api/session/{session_id}/diff")))
            .await?;
        decode_list(&v["data"], |item| {
            Ok(serde_json::from_value::<g::FileDiffInfo>(item.clone())?.into())
        })
    }

    /// Returns what the session's model sees now, since its last compaction.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn context(&self, session_id: &str) -> Result<SessionContext, Error> {
        let v =
            Self::json(self.request(Method::GET, &format!("/api/session/{session_id}/context")))
                .await?;
        Ok(SessionContext::from_json(&v))
    }

    /// Returns the branch checked out in `directory`, when it's in a
    /// repository on one.
    ///
    /// The server answers without a provider until it has looked at the
    /// folder, so such an answer is asked again a few times.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn branch(&self, directory: &str) -> Result<Option<String>, Error> {
        /// How often an answer without a provider is asked again, about
        /// three seconds in all.
        const TRIES: u32 = 10;
        let mut v = self.list("/api/vcs", directory, &[]).await?;
        for _ in 1..TRIES {
            if v.get("provider").is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            v = self.list("/api/vcs", directory, &[]).await?;
        }
        Ok(v["branch"]["current"]
            .as_str()
            .filter(|b| !b.is_empty())
            .map(str::to_owned))
    }

    /// Returns the uncommitted changes in `directory`'s repository, as diffs.
    ///
    /// Each file's patch compares it with the last commit, so staged and
    /// unstaged changes show together. Untracked files count as added.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or `directory` has no repository.
    pub async fn working_changes(&self, directory: &str) -> Result<Vec<FileDiff>, Error> {
        let v = self
            .list(
                "/api/vcs/diff",
                directory,
                &[("mode", "working"), ("untracked", "files")],
            )
            .await?;
        decode_list(&v, |item| {
            Ok(serde_json::from_value::<g::FileDiffInfo>(item.clone())?.into())
        })
    }

    /// Returns the files the agent changed in `from`'s turn through `to`'s.
    ///
    /// Both are user messages; without `to`, only `from`'s turn counts. The
    /// patches compare the agent's own snapshots, so edits the user made to
    /// the files since don't show.
    ///
    /// # Errors
    ///
    /// Fails when a message isn't in the session, `to` comes before `from`,
    /// or the server can't be reached.
    pub async fn diff_since(
        &self,
        session_id: &str,
        from: &str,
        to: Option<&str>,
    ) -> Result<Vec<FileDiff>, Error> {
        let mut req = self
            .request(Method::GET, &format!("/api/session/{session_id}/diff"))
            .query(&[("from", from)]);
        if let Some(to) = to {
            req = req.query(&[("to", to)]);
        }
        let v = Self::json(req).await?;
        decode_list(&v["data"], |item| {
            Ok(serde_json::from_value::<g::FileDiffInfo>(item.clone())?.into())
        })
    }

    /// Stages an undo back to before `message_id`.
    ///
    /// With `files`, the agent's file changes are restored right away and the
    /// result lists exactly what changed on disk, including any of the user's
    /// own edits to those files that the restore removed. Until it is kept
    /// ([`Client::commit_revert`]), [`Client::cancel_revert`] puts every file
    /// back as it was. Without `files`, nothing on disk changes and the result
    /// lists no files.
    ///
    /// # Errors
    ///
    /// Fails when the message isn't in the session or the server can't be reached.
    pub async fn stage_revert(
        &self,
        session_id: &str,
        message_id: &str,
        files: bool,
    ) -> Result<Revert, Error> {
        let body = json!({ "messageID": message_id, "files": files });
        let v = Self::json(
            self.request(
                Method::POST,
                &format!("/api/session/{session_id}/revert/stage"),
            )
            .json(&body),
        )
        .await?;
        Ok(serde_json::from_value::<g::SessionRevert>(v["data"].clone())?.into())
    }

    /// Keeps a staged undo: the messages after the boundary are removed for good.
    ///
    /// # Errors
    ///
    /// Fails when nothing is staged or the server can't be reached.
    pub async fn commit_revert(&self, session_id: &str) -> Result<(), Error> {
        Self::send(
            self.request(
                Method::POST,
                &format!("/api/session/{session_id}/revert/commit"),
            )
            .json(&json!({})),
        )
        .await?;
        Ok(())
    }

    /// Cancels a staged undo, restoring the conversation and files.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn cancel_revert(&self, session_id: &str) -> Result<(), Error> {
        Self::send(self.request(Method::DELETE, &format!("/api/session/{session_id}/revert")))
            .await?;
        Ok(())
    }

    /// Stops the session's current run.
    ///
    /// # Errors
    ///
    /// Fails when the session doesn't exist or the server can't be reached.
    pub async fn interrupt(&self, session_id: &str) -> Result<(), Error> {
        Self::send(self.request(
            Method::POST,
            &format!("/api/session/{session_id}/interrupt"),
        ))
        .await?;
        Ok(())
    }

    /// Opens the live event stream.
    ///
    /// The stream ends when the connection drops. Read it promptly, on a task
    /// of its own: the server fails the stream for a slow reader. After it ends,
    /// open a new one and reload state, since events in between are lost.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or rejects the password. Items
    /// fail when the connection breaks or an event can't be decoded.
    pub async fn events(&self) -> Result<Events, Error> {
        let response = Self::send(self.request(Method::GET, "/api/event")).await?;
        let bytes = response.bytes_stream().map_err(Error::from);
        let stream = SseByteStream::new(bytes).filter_map(|item| {
            std::future::ready(match item {
                Ok(sse) => sse
                    .data
                    .map(|data| Event::parse(&data).map_err(Error::from)),
                Err(e) => Some(Err(Error::other(format!("event stream ended: {e}")))),
            })
        });
        Ok(Events {
            inner: Box::pin(stream),
        })
    }
}

/// A live event stream from one server; see [`Client::events`].
///
/// Dropping it closes the connection.
pub struct Events {
    inner: Pin<Box<dyn Stream<Item = Result<Event, Error>> + Send>>,
}

impl Events {
    /// Waits for the next event; `None` when the connection closed.
    pub async fn next(&mut self) -> Option<Result<Event, Error>> {
        self.inner.next().await
    }
}

impl Stream for Events {
    type Item = Result<Event, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Events").finish_non_exhaustive()
    }
}

/// Decodes each item of a JSON array, skipping items `decode` rejects.
fn each<T>(list: &Value, decode: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    list.as_array()
        .map(|items| items.iter().filter_map(decode).collect())
        .unwrap_or_default()
}

/// Decodes each item of a JSON array, skipping kinds the client doesn't know.
fn decode_list<T>(
    list: &Value,
    decode: impl Fn(&Value) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let Some(items) = list.as_array() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(decode(item)?);
    }
    Ok(out)
}

/// The characters a path segment keeps as they are: letters, digits and
/// `-._~`; anything else is percent-encoded.
const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `name` as one segment of a request path.
fn segment(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, SEGMENT).to_string()
}

#[cfg(test)]
mod tests {
    use super::on_this_computer;

    #[test]
    fn this_computers_addresses_are_told_from_others() {
        for own in [
            "http://127.0.0.1:4096",
            "http://localhost:1",
            "http://[::1]:80",
        ] {
            assert!(on_this_computer(own), "{own}");
        }
        for other in ["https://example.org", "http://192.168.1.4:4096", "nowhere"] {
            assert!(!on_this_computer(other), "{other}");
        }
    }
}
