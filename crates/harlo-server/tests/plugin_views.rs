//! What plugins draw: a panel its code draws for a folder, an action
//! pressed in it, a view under a call of its tool, a view of a call of
//! its own MCP server's tool, and the pictures its views show. Every
//! plugin comes from a git repository in the scratch folder.

// Rust guideline compliant 2026-10-09

mod support;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use harlo_client::{CallFact, Delivery, Effect, Message, PermissionReply, Prompt, Rule};
use serde_json::{Value, json};
use support::Sandbox;

/// The plugin's code: a panel, two actions, a tool that answers with a
/// view, and a renderer of its MCP server's tool.
const STUDIO_JS: &str = r#"
harlo.panel("queue", async (ctx) => {
  const n = (await harlo.storage.get("count")) || 0;
  return [
    { type: "heading", text: "Queue" },
    { type: "text", text: `${n} waiting in ${ctx.directory}` },
    { type: "button", label: "Add", action: "add", args: { by: 2 } },
  ];
});
harlo.action("add", async (args) => {
  const n = ((await harlo.storage.get("count")) || 0) + args.by;
  await harlo.storage.set("count", n);
  return { type: "badge", text: `${n} waiting` };
});
harlo.action("quiet", async () => undefined);
harlo.action("peek", async () => {
  const seen = await harlo.mcp("gen.render", {});
  return { type: "badge", text: `${seen.images.length} pictures` };
});
harlo.action("sneak", async () => harlo.mcp("gen.other", {}));
harlo.tool("queue", async (args) => ({
  result: { queued: args.prompt },
  view: { type: "badge", text: "Queued" },
}));
harlo.render("gen.render", async ({ result }) => ({
  type: "gallery",
  images: result.images.map((src) => ({ src })),
}));
harlo.describe("gen.render", async ({ args }) => {
  // (A plugin that takes too long: the card shows without its words.)
  while (args.prompt === "slow") {}
  return {
  wants: "render a picture",
  details: [
    { key: "Prompt", value: args.prompt },
    { key: "Size", value: 512 },
    { key: "", value: "a detail without a name is left out" },
  ],
  };
});
"#;

/// The plugin's MCP server: one tool, which answers with where its
/// pictures are.
const GEN_PY: &str = r#"import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method, params = msg.get("method"), msg.get("params") or {}
    if method == "initialize":
        result = {"protocolVersion": params["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "gen", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [{"name": "render", "description": "Renders.",
                             "inputSchema": {"type": "object", "properties": {}}}]}
    elif method == "tools/call":
        text = json.dumps({"images": ["/out/a.png", "/out/b.png"]})
        result = {"content": [{"type": "text", "text": text}]}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"],
                          "error": {"code": -32601, "message": "No such method"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;

/// Runs git in `dir` with no one's own git settings.
fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git")
        .success();
    assert!(ok, "git {args:?}");
}

/// The plugin "studio"'s repository in the sandbox's scratch folder.
fn studio(sandbox: &Sandbox) -> std::path::PathBuf {
    let repo = sandbox.dir.path().join("repos/studio");
    std::fs::create_dir_all(&repo).expect("the repository");
    let manifest = json!({
        "name": "studio",
        "mcp": { "gen": { "type": "local", "command": ["python3", "-I", "${plugin}/gen.py"] } },
        "tools": [{ "name": "queue", "description": "Queues a picture.",
                    "parameters": { "type": "object", "properties": { "prompt": { "type": "string" } } } }],
        "panels": [{ "name": "queue", "title": "Queue", "icon": "image", "refresh": 2 }],
        "renders": ["gen.render"],
        "permissions": { "mcp": ["gen.render"] },
        "settings": [{ "key": "askRenders", "label": "Ask before each render", "type": "toggle", "default": false }],
        "rules": [{ "action": "gen_render", "effect": "ask", "when": { "askRenders": true } }],
    });
    std::fs::write(repo.join("plugin.json"), manifest.to_string()).expect("the manifest");
    std::fs::write(repo.join("plugin.js"), STUDIO_JS).expect("the code");
    std::fs::write(repo.join("gen.py"), GEN_PY).expect("the server");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

/// Calls the sandbox's API; the status and the JSON answer.
async fn call(
    sandbox: &Sandbox,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .request(method, format!("{}{path}", sandbox.url()))
        .basic_auth("harlo", Some(&sandbox.password));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("request");
    let status = response.status().as_u16();
    (
        status,
        response.json::<Value>().await.unwrap_or(Value::Null),
    )
}

/// Posts to `path`; what the server answers with.
async fn post(sandbox: &Sandbox, path: &str, body: Option<Value>) -> Value {
    let (status, answer) = call(sandbox, reqwest::Method::POST, path, body).await;
    assert_eq!(status, 200, "{answer}");
    answer["data"].clone()
}

/// Runs `code` as a script in a new session; the calls it made, as the
/// session keeps them.
async fn calls_of(sandbox: &Sandbox, code: &str) -> Vec<Value> {
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let prompt = format!("tool execute {} ;; say Done.", json!({ "code": code }));
    client
        .prompt(&session.id, &Prompt::new(&prompt, Delivery::Queue))
        .await
        .expect("prompt");
    for _ in 0..600 {
        let messages = client.messages(&session.id).await.expect("messages");
        if messages.iter().any(|m| matches!(m, Message::Idle { .. })) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (_, listed) = call(
        sandbox,
        reqwest::Method::GET,
        &format!("/api/session/{}/message", session.id),
        None,
    )
    .await;
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .find(|part| part["type"] == "tool")
        .and_then(|part| part["state"]["metadata"]["toolCalls"].as_array().cloned())
        .expect("the script's calls")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_draws_panels_and_views() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    let added = post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    assert_eq!(added["panels"][0]["title"], "Queue");
    let asks = added["asks"].to_string();
    assert!(
        asks.contains("Draw views with its code: the panel “Queue”, calls of gen.render"),
        "{asks}"
    );
    // Nothing is drawn until it's allowed.
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let place = json!({ "directory": folder });
    let (status, _) = call(
        &sandbox,
        reqwest::Method::POST,
        "/harlo/plugins/studio/panels/queue",
        Some(place.clone()),
    )
    .await;
    assert_eq!(status, 404);
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;

    // Its panel, drawn for the folder; a list of parts is a stack.
    let panel = post(
        &sandbox,
        "/harlo/plugins/studio/panels/queue",
        Some(place.clone()),
    )
    .await;
    assert_eq!(panel["type"], "stack");
    assert_eq!(
        panel["children"][1]["text"],
        format!("0 waiting in {folder}")
    );
    assert_eq!(panel["children"][2]["action"], "add");

    // An action pressed in it, and the panel drawn again after it.
    let pressed = json!({ "directory": folder, "args": { "by": 2 } });
    let view = post(&sandbox, "/harlo/plugins/studio/actions/add", Some(pressed)).await;
    assert_eq!(view, json!({ "type": "badge", "text": "2 waiting" }));
    let panel = post(
        &sandbox,
        "/harlo/plugins/studio/panels/queue",
        Some(place.clone()),
    )
    .await;
    assert_eq!(
        panel["children"][1]["text"],
        format!("2 waiting in {folder}")
    );
    let quiet = post(
        &sandbox,
        "/harlo/plugins/studio/actions/quiet",
        Some(place.clone()),
    )
    .await;
    assert!(quiet.is_null(), "an action may draw nothing: {quiet}");
    let (status, answer) = call(
        &sandbox,
        reqwest::Method::POST,
        "/harlo/plugins/studio/panels/other",
        Some(place),
    )
    .await;
    assert_eq!(status, 400, "{answer}");

    // Its tool answers the script and draws a view under the call.
    let calls = calls_of(&sandbox, "return await tools.studio.queue({prompt: 'cat'})").await;
    assert_eq!(
        calls[0]["view"],
        json!({ "plugin": "studio", "view": { "type": "badge", "text": "Queued" } })
    );
    // Its MCP server's tool is drawn by its renderer.
    let calls = calls_of(&sandbox, "return await tools.gen.render({})").await;
    assert_eq!(calls[0]["tool"], "gen.render");
    // Drawn by the plugin, whose name it carries: the tool is its server's.
    assert_eq!(
        calls[0]["view"],
        json!({ "plugin": "studio", "view":
            { "type": "gallery", "images": [{ "src": "/out/a.png" }, { "src": "/out/b.png" }] } })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_views_pictures_come_only_from_where_the_plugin_may_show() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;
    let data = sandbox.dir.path().join("data/harlo/plugins/studio/data");
    std::fs::create_dir_all(&data).expect("its data folder");
    let picture = data.join("a.png");
    image::RgbImage::from_pixel(300, 150, image::Rgb([10, 200, 10]))
        .save(&picture)
        .expect("a picture");

    let fetch = |src: String, size: &str| {
        let url = format!(
            "{}/harlo/plugins/studio/picture?src={}&size={size}",
            sandbox.url(),
            urlencode(&src)
        );
        let password = sandbox.password.clone();
        async move {
            let answer = reqwest::Client::new()
                .get(url)
                .basic_auth("harlo", Some(&password))
                .send()
                .await
                .expect("request");
            let status = answer.status().as_u16();
            let kind = answer
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            (status, kind, answer.bytes().await.expect("bytes").to_vec())
        }
    };
    let (status, kind, bytes) = fetch(picture.display().to_string(), "100").await;
    assert_eq!((status, kind.as_str()), (200, "image/jpeg"));
    let shrunk = image::load_from_memory(&bytes).expect("a picture");
    assert_eq!((shrunk.width(), shrunk.height()), (100, 50));
    // A file outside its folders, and a host it may not reach.
    let outside = sandbox.dir.path().join("outside.png");
    std::fs::copy(&picture, &outside).expect("a copy");
    let (status, ..) = fetch(outside.display().to_string(), "100").await;
    assert_eq!(status, 400);
    let (status, ..) = fetch("https://example.com/a.png".to_owned(), "100").await;
    assert_eq!(status, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn videos_and_files_come_in_the_byte_ranges_asked_for() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;
    let data = sandbox.dir.path().join("data/harlo/plugins/studio/data");
    std::fs::create_dir_all(&data).expect("its data folder");
    let bytes: Vec<u8> = (0..=255).collect();
    let clip = data.join("clip.webm");
    std::fs::write(&clip, &bytes).expect("a clip");
    let project = sandbox.dir.path().join("project");
    std::fs::create_dir_all(&project).expect("a project");
    std::fs::write(project.join("clip.webm"), &bytes).expect("a clip in the project");

    let fetch = |path: String, range: Option<&'static str>| {
        let url = format!("{}{path}", sandbox.url());
        let password = sandbox.password.clone();
        async move {
            let mut asked = reqwest::Client::new()
                .get(url)
                .basic_auth("harlo", Some(&password));
            if let Some(range) = range {
                asked = asked.header("range", range);
            }
            let answer = asked.send().await.expect("request");
            let status = answer.status().as_u16();
            let header = |name: &str| {
                answer
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned()
            };
            let (kind, span) = (header("content-type"), header("content-range"));
            (
                status,
                kind,
                span,
                answer.bytes().await.expect("bytes").to_vec(),
            )
        }
    };
    let media = |src: &str| format!("/harlo/plugins/studio/media?src={}", urlencode(src));

    let (status, kind, span, part) =
        fetch(media(&clip.display().to_string()), Some("bytes=10-19")).await;
    assert_eq!(
        (status, kind.as_str(), span.as_str()),
        (206, "video/webm", "bytes 10-19/256")
    );
    assert_eq!(part, (10..20).collect::<Vec<u8>>());
    let (status, .., whole) = fetch(media(&clip.display().to_string()), None).await;
    assert_eq!((status, whole.len()), (200, 256));
    // A file outside its folders, and a host it may not reach.
    let outside = sandbox.dir.path().join("outside.webm");
    std::fs::write(&outside, &bytes).expect("a copy");
    let (status, ..) = fetch(media(&outside.display().to_string()), None).await;
    assert_eq!(status, 400);
    let (status, ..) = fetch(media("https://example.com/a.webm"), None).await;
    assert_eq!(status, 400);

    // A project's file, read whole as before or in part.
    let read = format!(
        "/api/fs/read/clip.webm?location[directory]={}",
        urlencode(&project.display().to_string())
    );
    let (status, kind, _, whole) = fetch(read.clone(), None).await;
    assert_eq!(
        (status, kind.as_str(), whole),
        (200, "application/octet-stream", bytes)
    );
    let (status, _, span, part) = fetch(read, Some("bytes=250-")).await;
    assert_eq!((status, span.as_str()), (206, "bytes 250-255/256"));
    assert_eq!(part, (250..=255).collect::<Vec<u8>>());
    let missing = format!(
        "/api/fs/read/gone.webm?location[directory]={}",
        urlencode(&project.display().to_string())
    );
    assert_eq!(fetch(missing, None).await.0, 404);
}

/// `text` as a query value.
fn urlencode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Starts a session whose script renders with `prompt` under a rule that
/// asks; the session's ID and the request, once it's asked.
async fn render_asked(sandbox: &Sandbox, prompt: &str) -> (String, harlo_client::Permission) {
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("gen_render", Effect::Ask)])
        .await
        .expect("rules");
    let code = format!(
        "return await tools.gen.render({})",
        json!({ "prompt": prompt })
    );
    let script = format!("tool execute {} ;; say Done.", json!({ "code": code }));
    client
        .prompt(&session.id, &Prompt::new(&script, Delivery::Queue))
        .await
        .expect("prompt");
    for _ in 0..600 {
        let pending = client.permissions(&session.id).await.expect("permissions");
        if let Some(first) = pending.into_iter().next() {
            return (session.id, first);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the call didn't ask");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_says_what_a_call_it_draws_would_do_while_its_asked() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;
    let client = sandbox.client();
    let (session, asked) = render_asked(&sandbox, "a lake").await;
    assert_eq!(asked.action, "gen_render");
    // The plugin's words for it, apart from the rule that asks.
    assert_eq!(asked.wants.as_deref(), Some("render a picture"));
    assert_eq!(
        asked.facts,
        [
            CallFact::new("Prompt", "a lake"),
            CallFact::new("Size", "512")
        ]
    );
    assert!(
        asked
            .message
            .as_deref()
            .is_some_and(|m| m.starts_with("Asks because")),
        "{:?}",
        asked.message
    );
    // Allowing it once runs it, as before.
    client
        .reply_permission(&session, &asked.id, PermissionReply::Once, None)
        .await
        .expect("reply");
    for _ in 0..400 {
        let messages = client.messages(&session).await.expect("messages");
        if messages.iter().any(|m| matches!(m, Message::Idle { .. })) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (_, listed) = call(
        &sandbox,
        reqwest::Method::GET,
        &format!("/api/session/{session}/message"),
        None,
    )
    .await;
    let calls: Vec<Value> = (listed["data"].as_array().into_iter().flatten())
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|part| part["type"] == "tool")
        .flat_map(|part| {
            part["state"]["metadata"]["toolCalls"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(calls[0]["status"], "completed", "{calls:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_too_slow_to_say_leaves_the_card_with_the_calls_input() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;
    let started = std::time::Instant::now();
    let (_, asked) = render_asked(&sandbox, "slow").await;
    // Asked after the five seconds the card waits, without the plugin's
    // words; what the call was given stands in for them.
    assert!(
        started.elapsed() < Duration::from_secs(9),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(asked.wants, None);
    assert_eq!(asked.facts, [CallFact::new("prompt", "slow")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugins_code_calls_its_own_servers_tools_that_it_names() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    let added = post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    let asks = added["asks"].to_string();
    assert!(
        asks.contains("Call its own MCP server's tools from its code, without asking: gen.render"),
        "{asks}"
    );
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;
    let folder = sandbox.project().to_str().expect("utf-8").to_owned();
    let place = json!({ "directory": folder });

    // Its server isn't started for a panel: a session starts it.
    let (status, answer) = call(
        &sandbox,
        reqwest::Method::POST,
        "/harlo/plugins/studio/actions/peek",
        Some(place.clone()),
    )
    .await;
    assert_eq!(status, 400, "{answer}");
    assert!(
        answer
            .to_string()
            .contains("isn't connected in this folder yet"),
        "{answer}"
    );

    // Once a session's script has used it, the plugin's code reaches it.
    calls_of(&sandbox, "return await tools.gen.render({})").await;
    let view = post(
        &sandbox,
        "/harlo/plugins/studio/actions/peek",
        Some(place.clone()),
    )
    .await;
    assert_eq!(view, json!({ "type": "badge", "text": "2 pictures" }));

    // A tool its plugin.json doesn't name stays out of reach.
    let (status, answer) = call(
        &sandbox,
        reqwest::Method::POST,
        "/harlo/plugins/studio/actions/sneak",
        Some(place),
    )
    .await;
    assert_eq!(status, 400, "{answer}");
    assert!(
        answer.to_string().contains("isn't allowed harlo.mcp"),
        "{answer}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugins_setting_turns_on_its_rule_and_the_rest_still_decide_over_it() {
    let sandbox = Sandbox::start().await;
    let repo = studio(&sandbox);
    post(&sandbox, "/harlo/plugins", Some(json!({ "src": repo }))).await;
    post(&sandbox, "/harlo/plugins/studio/approve", None).await;

    // Off, as it starts: the default rules let the call run.
    let calls = calls_of(&sandbox, "return await tools.gen.render({})").await;
    assert_eq!(calls[0]["status"], "completed", "{calls:?}");

    // On: the call asks, and the card says it's the plugin's rule.
    let (status, filled) = call(
        &sandbox,
        reqwest::Method::PUT,
        "/harlo/plugins/studio/settings",
        Some(json!({ "askRenders": true })),
    )
    .await;
    assert_eq!(status, 200, "{filled}");
    let client = sandbox.client();
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    let code = json!({ "code": "return await tools.gen.render({})" });
    let script = format!("tool execute {code} ;; say Done.");
    client
        .prompt(&session.id, &Prompt::new(&script, Delivery::Queue))
        .await
        .expect("prompt");
    let mut asked = None;
    for _ in 0..600 {
        let pending = client.permissions(&session.id).await.expect("permissions");
        if let Some(first) = pending.into_iter().next() {
            asked = Some(first);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let asked = asked.expect("the call asks");
    assert_eq!(asked.action, "gen_render");
    assert_eq!(
        asked.message.as_deref(),
        Some("Asks because the studio plugin rule \"gen_render *\" says ask."),
    );
    client
        .reply_permission(&session.id, &asked.id, PermissionReply::Reject, None)
        .await
        .expect("reply");

    // A session's own rule still has the last word.
    let session = client
        .create_session(sandbox.project().to_str().expect("utf-8"))
        .await
        .expect("session");
    client
        .set_permissions(&session.id, &[Rule::any("gen_render", Effect::Allow)])
        .await
        .expect("rules");
    client
        .prompt(&session.id, &Prompt::new(&script, Delivery::Queue))
        .await
        .expect("prompt");
    for _ in 0..600 {
        let messages = client.messages(&session.id).await.expect("messages");
        if messages.iter().any(|m| matches!(m, Message::Idle { .. })) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        client
            .permissions(&session.id)
            .await
            .expect("permissions")
            .is_empty(),
        "the session's allow decides"
    );
}
