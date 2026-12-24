//! Local models through the server's API, against stand-ins: what the
//! computer can run, each engine installed, its models listed, got and
//! served, the running server offered as a provider that answers, and
//! servers that outlive the Harlo server and are found again.
//!
//! Engines, models and tools are the stand-ins of
//! `harlo-core/tests/standins`; model servers listen on ports of the
//! test's own, never an engine's usual one.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-core/tests/standins/mod.rs"]
mod standins;
mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use harlo_client::{
    Client, EventKind, LocalEngine, LocalJobKind, LocalModelState, LocalModels, LocalServerState,
    ModelRef,
};
use serde_json::Value;
use standins::World;
use support::{Sandbox, until};

/// How long a test waits for an engine to get somewhere.
const WAIT: Duration = Duration::from_secs(60);

/// A private server among stand-in engines.
struct Local {
    /// The sites and tools.
    world: World,
    /// The server.
    sandbox: Sandbox,
    /// Its client.
    client: Client,
    /// The first of the ports its model servers get.
    ports: u16,
}

impl Local {
    /// A server on `computer`, which has looked at it.
    async fn start(computer: &str) -> Self {
        let world = World::start();
        let ports = standins::free_ports();
        let env = world.env(computer, ports);
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let sandbox = Sandbox::start_with_env(&env).await;
        let client = sandbox.client();
        client.local_look().await.expect("looking");
        let local = Self {
            world,
            sandbox,
            client,
            ports,
        };
        local
            .wait("the computer and the releases", |state| {
                let known = state
                    .engines
                    .iter()
                    .all(|e| !e.suits || e.latest.is_some() || e.latest_error.is_some());
                (state.computer.is_some() && known).then_some(())
            })
            .await;
        local
    }

    /// The sandbox's folder.
    fn root(&self) -> PathBuf {
        self.sandbox
            .project()
            .parent()
            .expect("the sandbox")
            .to_owned()
    }

    /// Waits until `pick` takes the state of local models.
    async fn wait<T>(&self, what: &str, pick: impl Fn(&LocalModels) -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            let state = self
                .client
                .local_models()
                .await
                .expect("the state")
                .expect("a server that runs models");
            if let Some(found) = pick(&state) {
                return found;
            }
            assert!(
                started.elapsed() < WAIT,
                "waiting for {what}; the state is {state:#?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// `engine` as the server tells it now.
    async fn engine(&self, engine: &str) -> LocalEngine {
        self.wait("the engine", |state| {
            state.engines.iter().find(|e| e.id == engine).cloned()
        })
        .await
    }

    /// Waits until `engine` has nothing under way; gives it.
    async fn idle(&self, engine: &str) -> LocalEngine {
        self.wait(&format!("{engine} to finish"), |state| {
            state
                .engines
                .iter()
                .find(|e| e.id == engine && e.job.is_none())
                .cloned()
        })
        .await
    }

    /// Installs `engine` and waits for it; gives it as installed.
    async fn install(&self, engine: &str) -> LocalEngine {
        self.client.local_install(engine).await.expect("installing");
        let done = self.idle(engine).await;
        assert_eq!(done.error, None, "{engine} installed");
        assert!(done.installed.is_some(), "{done:#?}");
        done
    }

    /// Gets `model` for `engine` and waits for it.
    async fn get(&self, engine: &str, model: &str) {
        self.client.local_get(engine, model).await.expect("getting");
        let done = self.idle(engine).await;
        assert_eq!(done.error, None, "{model} downloaded");
    }

    /// Waits until `engine`'s server answers; gives the engine.
    async fn ready(&self, engine: &str) -> LocalEngine {
        self.wait(&format!("{engine}'s server"), |state| {
            let found = state.engines.iter().find(|e| e.id == engine)?;
            assert_ne!(
                found.server.state,
                LocalServerState::Failed,
                "{engine}'s server failed: {}",
                found.server.why
            );
            (found.server.state == LocalServerState::Ready && found.job.is_none())
                .then(|| found.clone())
        })
        .await
    }

    /// Stops `engine`'s server and waits until it's stopped.
    async fn stop(&self, engine: &str) {
        self.client
            .local_switch(engine, false)
            .await
            .expect("stopping");
        self.wait(&format!("{engine}'s server to stop"), |state| {
            let found = state.engines.iter().find(|e| e.id == engine)?;
            (found.server.state == LocalServerState::Stopped && found.job.is_none()).then_some(())
        })
        .await;
    }

    /// The models of provider `provider` the server offers, with their
    /// contexts.
    async fn provided(&self, provider: &str) -> Vec<(String, Option<u64>)> {
        let project = self.sandbox.project().to_string_lossy().into_owned();
        self.client
            .models(&project)
            .await
            .expect("the models")
            .into_iter()
            .filter(|m| m.provider_id == provider)
            .map(|m| (m.id, m.context))
            .collect()
    }

    /// Waits until provider `provider` offers models; gives them.
    async fn offered(&self, provider: &str) -> Vec<(String, Option<u64>)> {
        let started = Instant::now();
        loop {
            let models = self.provided(provider).await;
            if !models.is_empty() {
                return models;
            }
            assert!(started.elapsed() < WAIT, "{provider} never offered a model");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        // Model servers outlive the server that started them.
        standins::stop_all_in(&self.root().join("home"));
    }
}

/// How the stand-in model server at `address` was started.
async fn started_as(address: &str) -> Value {
    reqwest::get(format!("http://{address}/args"))
        .await
        .expect("the model server")
        .json()
        .await
        .expect("its answer")
}

/// Whether anything answers at `address`.
async fn answers(address: &str) -> bool {
    reqwest::get(format!("http://{address}/health"))
        .await
        .is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_tells_what_its_computer_can_run() {
    let local = Local::start(&standins::big_computer()).await;
    let state = local.wait("the state", |state| Some(state.clone())).await;
    let computer = state.computer.expect("the computer");
    assert_eq!(computer.graphics, "NVIDIA GeForce RTX 5090 · 32 GB");
    assert_eq!(computer.memory, "96 GB");
    assert_eq!(computer.disk.as_deref(), Some("700 GB free"));
    let folder = state.folder.expect("the folder");
    assert!(folder.ends_with("data/harlo"), "{folder}");

    let ids: Vec<&str> = state.engines.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids,
        ["ollama", "llamacpp", "vllm", "strata", "basalt", "ninfer"]
    );
    let versions = [
        standins::OLLAMA_VERSION,
        standins::LLAMACPP_VERSION,
        standins::VLLM_VERSION,
        standins::STRATA_VERSION,
        standins::BASALT_VERSION,
        standins::NINFER_VERSION,
    ];
    for (engine, version) in state.engines.iter().zip(versions) {
        assert!(engine.suits, "{} suits: {}", engine.name, engine.why);
        assert_eq!(engine.installed, None, "{}", engine.name);
        assert_eq!(
            engine.latest.as_ref().map(|l| l.version.as_str()),
            Some(version),
            "{}: {:?}",
            engine.name,
            engine.latest_error
        );
        assert_eq!(engine.server.state, LocalServerState::Stopped);
        assert!(!engine.update);
    }
    // Their servers get ports of this test's own.
    assert_eq!(
        state.engines[2].server.address,
        format!("127.0.0.1:{}", local.ports + 2)
    );
    assert!(state.engines[2].searches);
    assert_eq!(state.engines[4].context, 65_536);

    // What can't be done is refused in words.
    let unknown = local
        .client
        .local_install("turbo")
        .await
        .expect_err("no such engine");
    assert!(unknown.to_string().contains("no engine turbo"), "{unknown}");
    let early = local
        .client
        .local_switch("vllm", true)
        .await
        .expect_err("not installed");
    assert!(early.to_string().contains("Install vLLM first"), "{early}");
    let odd = local
        .client
        .local_context("basalt", 1234)
        .await
        .expect_err("an odd context");
    assert!(odd.to_string().contains("1234"), "{odd}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_a_card_is_offered_only_what_runs_on_it() {
    let local = Local::start(&standins::plain_computer()).await;
    let state = local.wait("the state", |state| Some(state.clone())).await;
    let suited: Vec<&str> = state
        .engines
        .iter()
        .filter(|e| e.suits)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(suited, ["ollama", "llamacpp"]);
    let vllm = &state.engines[2];
    assert_eq!(vllm.why, "Needs an NVIDIA card.");
    // What doesn't suit isn't asked about, and can't be installed.
    assert_eq!(vllm.latest, None);
    assert!(
        !local
            .world
            .asked()
            .iter()
            .any(|path| path.contains("astral-sh")),
        "{:?}",
        local.world.asked()
    );
    let refused = local
        .client
        .local_install("vllm")
        .await
        .expect_err("it doesn't suit");
    assert_eq!(refused.server_message(), Some("Needs an NVIDIA card."));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mac_is_shown_only_the_engines_harlo_sets_up_there() {
    let local = Local::start(&standins::mac_computer()).await;
    let state = local.wait("the state", |state| Some(state.clone())).await;
    let listed: Vec<&str> = state.engines.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(listed, ["ollama", "llamacpp", "vllm", "mlx"]);
    assert!(state.engines.iter().all(|e| e.suits), "{:?}", state.engines);
    // The others can't be installed by asking for them either.
    for engine in ["strata", "basalt", "ninfer"] {
        let refused = local
            .client
            .local_install(engine)
            .await
            .expect_err("it isn't set up on a Mac");
        let why = refused.server_message().unwrap_or_default().to_owned();
        assert!(why.contains("on a Mac"), "{engine}: {why}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_macs_vllm_is_the_one_for_apples_processors_with_mlx_models() {
    let local = Local::start(&standins::mac_computer()).await;
    let client = &local.client;
    // Its version is that of the Mac's own package.
    let vllm = local.install("vllm").await;
    let installed = vllm.installed.expect("installed");
    assert_eq!(installed.version, standins::VLLM_MAC_VERSION);
    assert!(!vllm.update);

    // Its models are the ones in MLX's format, sized by their files; not
    // the ones that embed text or need an account.
    let offers = client.local_offers("vllm", "").await.expect("its models");
    let ids: Vec<&str> = offers.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, [standins::VLLM_MAC_REPO]);
    assert_eq!(offers[0].title, "Qwen3-8B-4bit");
    assert!(
        offers[0].about.ends_with("fits in memory"),
        "{}",
        offers[0].about
    );

    local.get("vllm", standins::VLLM_MAC_REPO).await;
    client
        .local_serve("vllm", standins::VLLM_MAC_REPO)
        .await
        .expect("serving");
    let vllm = local.ready("vllm").await;
    assert_eq!(vllm.server.model.as_deref(), Some("Qwen3-8B-4bit"));
    local.stop("vllm").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mlx_serves_a_model_in_its_format_on_a_mac_and_isnt_listed_on_a_pc() {
    let local = Local::start(&standins::mac_computer()).await;
    let client = &local.client;
    let mlx = local.install("mlx").await;
    assert_eq!(
        mlx.installed.expect("installed").version,
        standins::MLX_VERSION
    );
    // It picks its context by itself, and its models can be searched.
    assert_eq!(mlx.contexts, [] as [u32; 0]);
    assert!(mlx.searches);
    let offers = client.local_offers("mlx", "").await.expect("its models");
    let ids: Vec<&str> = offers.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, [standins::VLLM_MAC_REPO]);

    local.get("mlx", standins::VLLM_MAC_REPO).await;
    client
        .local_serve("mlx", standins::VLLM_MAC_REPO)
        .await
        .expect("serving");
    let mlx = local.ready("mlx").await;
    // Its server names the model by its folder; the provider has it with
    // the context the model says is its own.
    let folder = local
        .root()
        .join("data/harlo/models/mlx-community__Qwen3-8B-4bit");
    assert_eq!(mlx.server.models, [folder.display().to_string()]);
    let models = local.offered("mlx").await;
    assert_eq!(models.len(), 1, "{models:?}");
    assert_eq!(models[0].1, Some(standins::MLX_CONTEXT));
    local.stop("mlx").await;

    // A PC doesn't list it, and says why when asked for it.
    let pc = Local::start(&standins::big_computer()).await;
    let state = pc.wait("the state", |state| Some(state.clone())).await;
    assert!(state.engines.iter().all(|e| e.id != "mlx"));
    let refused = pc
        .client
        .local_install("mlx")
        .await
        .expect_err("not on a PC");
    assert_eq!(
        refused.server_message(),
        Some("MLX runs on a Mac with an Apple processor.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn vllm_is_installed_given_a_model_and_answers_as_a_provider() {
    let local = Local::start(&standins::big_computer()).await;
    let client = &local.client;
    let mut events = client.events().await.expect("events");

    // Clients hear as the install goes on.
    client.local_install("vllm").await.expect("installing");
    until(&mut events, |kind| {
        matches!(kind, EventKind::LocalChanged).then_some(())
    })
    .await;
    let busy = client.local_install("vllm").await.expect_err("busy");
    assert!(busy.is_settled(), "{busy}");
    let vllm = local.idle("vllm").await;
    assert_eq!(vllm.error, None);
    let installed = vllm.installed.expect("installed");
    assert_eq!(installed.version, standins::VLLM_VERSION);
    assert!(installed.own);
    assert!(
        local
            .root()
            .join("data/harlo/engines/vllm/env/bin/vllm")
            .is_file()
    );

    // Its models: what fits by itself, anything by a search.
    let offers = client.local_offers("vllm", "").await.expect("its models");
    assert_eq!(offers.len(), 1, "{offers:?}");
    assert_eq!(offers[0].id, standins::VLLM_REPO);
    assert_eq!(offers[0].title, "Qwen3-8B");
    assert_eq!(offers[0].state, LocalModelState::None);
    let found = client.local_offers("vllm", "tiny").await.expect("a search");
    assert_eq!(found[0].id, standins::VLLM_SEARCHED);
    // A model must be here before it's served, and be one it was offered.
    let early = client
        .local_serve("vllm", standins::VLLM_SEARCHED)
        .await
        .expect_err("not here");
    assert_eq!(early.server_message(), Some("Get the model first."));
    let unknown = client
        .local_get("vllm", "Nobody/Nothing")
        .await
        .expect_err("not offered");
    assert!(unknown.is_not_found(), "{unknown}");

    // A model offered by an earlier list can still be got after a search
    // that didn't find it: lists can end in another order than asked.
    let none = client.local_offers("vllm", "nothing like it").await;
    assert_eq!(none.expect("a search").len(), 0);
    local.get("vllm", standins::VLLM_REPO).await;
    let folder = local.root().join("data/harlo/models/Qwen__Qwen3-8B");
    assert!(folder.join("model-00002-of-00002.safetensors").is_file());
    assert!(!folder.join("onnx").exists());
    let offers = client.local_offers("vllm", "").await.expect("its models");
    assert_eq!(offers[0].state, LocalModelState::Ready);

    // Served: the server answers, and is a provider with the model.
    client
        .local_serve("vllm", standins::VLLM_REPO)
        .await
        .expect("serving");
    let vllm = local.ready("vllm").await;
    assert_eq!(vllm.server.model.as_deref(), Some("Qwen3-8B"));
    assert_eq!(vllm.server.models, ["Qwen3-8B"]);
    let offers = client.local_offers("vllm", "").await.expect("its models");
    assert_eq!(offers[0].state, LocalModelState::Served);
    assert_eq!(
        local.offered("vllm").await,
        [("Qwen3-8B".to_owned(), Some(40_960))]
    );
    let was = started_as(&vllm.server.address).await;
    let line = was["was"].as_str().expect("its command line");
    assert!(line.contains("--max-model-len auto"), "{line}");
    assert!(
        line.contains("--tool-call-parser hermes --reasoning-parser qwen3"),
        "{line}"
    );
    assert!(line.contains("--host 127.0.0.1"), "{line}");
    let answer = client
        .generate_text(
            "What colour is the sky on a clear day?",
            Some(&ModelRef {
                provider_id: "vllm".to_owned(),
                id: "Qwen3-8B".to_owned(),
                variant: None,
            }),
        )
        .await
        .expect("an answer");
    assert_eq!(answer.trim(), "blue.");

    // Another context takes hold when it starts again.
    client
        .local_context("vllm", 65_536)
        .await
        .expect("a context");
    client
        .local_serve("vllm", standins::VLLM_REPO)
        .await
        .expect("serving again");
    let vllm = local.ready("vllm").await;
    assert_eq!(vllm.context, 65_536);
    let was = started_as(&vllm.server.address).await;
    let line = was["was"].as_str().expect("its command line");
    assert!(line.contains("--max-model-len 65536"), "{line}");
    assert_eq!(
        local.offered("vllm").await,
        [("Qwen3-8B".to_owned(), Some(65_536))]
    );

    // Stopped: nothing answers there, and the provider is gone.
    local.stop("vllm").await;
    assert!(!answers(&vllm.server.address).await);
    assert_eq!(local.provided("vllm").await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn basalt_and_ninfer_are_built_and_serve_their_models() {
    let local = Local::start(&standins::big_computer()).await;
    let client = &local.client;

    // Both build from source at once, each its own job.
    client
        .local_install("basalt")
        .await
        .expect("installing Basalt");
    client
        .local_install("ninfer")
        .await
        .expect("installing NInfer");
    let basalt = local.idle("basalt").await;
    let ninfer = local.idle("ninfer").await;
    assert_eq!(basalt.error, None);
    assert_eq!(ninfer.error, None);
    assert_eq!(
        basalt.installed.map(|i| i.version).as_deref(),
        Some(standins::BASALT_VERSION)
    );
    assert_eq!(
        ninfer.installed.map(|i| i.version).as_deref(),
        Some(standins::NINFER_VERSION)
    );
    let engines = local.root().join("data/harlo/engines");
    assert!(
        engines
            .join("basalt/0.3.0/basalt-0.3.0/bin/basalt")
            .is_file()
    );
    assert!(
        engines
            .join("ninfer")
            .join(standins::NINFER_VERSION)
            .join("ninfer-1882c6ad/build/rtx5090-release/apps/ninfer-serve")
            .is_file()
    );
    let log = std::fs::read_to_string(engines.join("basalt/install.log")).unwrap_or_default();
    assert!(log.contains("Building the stand-in"), "{log}");

    // Basalt: only the packs in the format the newest build reads.
    let packs = client.local_offers("basalt", "").await.expect("its packs");
    let ids: Vec<&str> = packs.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [standins::BASALT_PACK, "Qwen3.8-FN-GSQ-RCO-IQ4_XS_v2.basalt"]
    );
    local.get("basalt", standins::BASALT_PACK).await;
    client
        .local_context("basalt", 131_072)
        .await
        .expect("a context");
    client
        .local_serve("basalt", standins::BASALT_PACK)
        .await
        .expect("serving");
    let basalt = local.ready("basalt").await;
    assert_eq!(basalt.server.models, ["Qwen3.8-FN-GSQ-RCO-IQ3_S"]);
    assert_eq!(
        local.offered("basalt").await,
        [("Qwen3.8-FN-GSQ-RCO-IQ3_S".to_owned(), Some(131_072))]
    );
    let settings: Value = serde_json::from_str(
        &std::fs::read_to_string(
            engines.join(format!("basalt/servers/basalt-{}.json", local.ports + 4)),
        )
        .expect("its settings"),
    )
    .expect("JSON");
    assert_eq!(settings["version"], 2);
    assert_eq!(settings["models"][0]["max-context"], 131_072);
    assert_eq!(settings["server"]["host"], "127.0.0.1");

    // NInfer beside it, on its own port, with its own settings.
    // A model published since this build can't be got or served.
    let models = client.local_offers("ninfer", "").await.expect("its models");
    assert_eq!(models.len(), 2, "{models:?}");
    assert_eq!(models[0].id, standins::NINFER_REPO);
    assert!(models[0].fits);
    assert_eq!(models[1].id, standins::NINFER_LATER_REPO);
    assert!(!models[1].fits, "{models:?}");
    assert!(
        models[1]
            .about
            .ends_with("not served by the NInfer build installed")
    );
    local.get("ninfer", standins::NINFER_REPO).await;
    client
        .local_serve("ninfer", standins::NINFER_REPO)
        .await
        .expect("serving");
    let ninfer = local.ready("ninfer").await;
    assert_eq!(ninfer.server.models, ["Qwen3.8-27B-NVFP4"]);
    assert_eq!(
        ninfer.server.address,
        format!("127.0.0.1:{}", local.ports + 5)
    );
    assert_eq!(
        local.offered("ninfer").await,
        [("Qwen3.8-27B-NVFP4".to_owned(), Some(65_536))]
    );
    assert_eq!(local.offered("basalt").await.len(), 1);

    local.stop("basalt").await;
    local.stop("ninfer").await;
    assert!(!answers(&basalt.server.address).await);
    assert!(!answers(&ninfer.server.address).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn strata_gets_its_model_as_it_starts_and_stops_by_its_own_command() {
    let mut local = Local::start(&standins::big_computer()).await;
    let client = local.client.clone();
    let strata = local.install("strata").await;
    assert_eq!(
        strata.installed.map(|i| i.version).as_deref(),
        Some(standins::STRATA_VERSION)
    );
    // Its installer wrote into the sandbox's home folder.
    assert!(local.root().join("home/.local/bin/strata").is_file());

    let models = client.local_offers("strata", "").await.expect("its models");
    // Nothing to get: it downloads a model itself when it starts with it.
    assert!(
        models.iter().all(|m| m.state == LocalModelState::Ready),
        "{models:?}"
    );
    let refused = client
        .local_get("strata", &models[0].id)
        .await
        .expect_err("no download");
    assert!(
        refused.to_string().contains("gets a model itself"),
        "{refused}"
    );

    client
        .local_serve("strata", &models[0].id)
        .await
        .expect("serving");
    let strata = local.ready("strata").await;
    assert_eq!(
        strata.server.model.as_deref(),
        Some(models[0].title.as_str())
    );
    let served = local.offered("strata").await;
    assert_eq!(served.len(), 1, "{served:?}");
    assert!(served[0].0.starts_with("strata-qwen-"), "{served:?}");
    let was = started_as(&strata.server.address).await;
    let line = was["was"].as_str().expect("its command line");
    assert!(
        line.contains("--access local --no-api-key --yes --no-tui"),
        "{line}"
    );

    // Its launcher is gone with the Harlo server that ran it: the one that
    // comes after stops it all the same.
    local.sandbox.restart().await;
    local.ready("strata").await;
    local.stop("strata").await;
    let started = Instant::now();
    while answers(&strata.server.address).await {
        assert!(started.elapsed() < WAIT, "Strata's server never stopped");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(local.provided("strata").await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn llama_cpp_and_ollama_serve_through_the_server_too() {
    let local = Local::start(&standins::big_computer()).await;
    let client = &local.client;

    let llama = local.install("llamacpp").await;
    assert_eq!(
        llama.installed.map(|i| i.version).as_deref(),
        Some(standins::LLAMACPP_VERSION)
    );
    let models = client
        .local_offers("llamacpp", "")
        .await
        .expect("its models");
    assert_ne!(models, [] as [harlo_client::LocalModel; 0]);
    let model = &models[0];
    local.get("llamacpp", &model.id).await;
    client
        .local_serve("llamacpp", &model.id)
        .await
        .expect("serving");
    let llama = local.ready("llamacpp").await;
    assert_eq!(llama.server.model.as_deref(), Some(model.title.as_str()));
    let served = local.offered("llamacpp").await;
    assert_eq!(served.len(), 1, "{served:?}");
    // The provider shows the model's own name.
    let project = local.sandbox.project().to_string_lossy().into_owned();
    let names: Vec<String> = client
        .models(&project)
        .await
        .expect("the models")
        .into_iter()
        .filter(|m| m.provider_id == "llamacpp")
        .map(|m| m.name)
        .collect();
    assert_eq!(names, std::slice::from_ref(&model.title));

    // Ollama serves whatever it has; a model is pulled through its server,
    // which getting one starts when it doesn't run.
    let tags = client.local_offers("ollama", "").await.expect("its models");
    let early = client
        .local_get("ollama", &tags[0].id)
        .await
        .expect_err("not installed yet");
    assert_eq!(early.server_message(), Some("Install Ollama first."));
    local.install("ollama").await;
    assert_eq!(
        local.idle("ollama").await.server.state,
        LocalServerState::Stopped
    );
    local.get("ollama", &tags[0].id).await;
    let ollama = local.ready("ollama").await;
    assert_eq!(ollama.error, None);
    let tags_now = client.local_offers("ollama", "").await.expect("its models");
    assert_eq!(tags_now[0].state, LocalModelState::Ready);
    let served = local.offered("ollama").await;
    assert_eq!(served[0].0, tags[0].id);

    local.stop("ollama").await;
    local.stop("llamacpp").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_server_outlives_the_server_and_is_found_or_started_again() {
    let mut local = Local::start(&standins::big_computer()).await;
    local.install("vllm").await;
    let offers = local
        .client
        .local_offers("vllm", "")
        .await
        .expect("its models");
    local.get("vllm", &offers[0].id).await;
    local
        .client
        .local_serve("vllm", &offers[0].id)
        .await
        .expect("serving");
    let before = local.ready("vllm").await;
    let address = before.server.address.clone();

    // The Harlo server is killed and starts again: the model server kept
    // running, and is this server's again without being started.
    local.sandbox.restart().await;
    assert!(answers(&address).await);
    let again = local.ready("vllm").await;
    assert_eq!(again.server.address, address);
    assert_eq!(again.server.model.as_deref(), Some("Qwen3-8B"));
    assert_eq!(again.installed, before.installed);
    assert_eq!(local.offered("vllm").await.len(), 1);

    // It died while the Harlo server was away: it's started again, since
    // it was left running.
    let home = local.root().join("home");
    local
        .sandbox
        .restart_after(|_| {
            standins::stop_all_in(&home);
        })
        .await;
    let revived = local.ready("vllm").await;
    assert!(answers(&revived.server.address).await);

    // Stopped stays stopped across a restart.
    local.stop("vllm").await;
    local.sandbox.restart().await;
    local.client.local_look().await.expect("looking");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let stopped = local.engine("vllm").await;
    assert_eq!(stopped.server.state, LocalServerState::Stopped);
    assert_eq!(stopped.job.map(|j| j.kind), None::<LocalJobKind>);
    assert!(!answers(&address).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_install_under_way_can_be_stopped_and_leaves_nothing_installed() {
    let local = Local::start(&standins::big_computer()).await;
    let client = &local.client;
    client.local_install("vllm").await.expect("installing");
    // One thing at a time for an engine.
    let busy = client.local_install("vllm").await.expect_err("busy");
    assert!(busy.is_settled(), "{busy}");
    assert_eq!(
        busy.server_message(),
        Some("vLLM is busy; wait for that or stop it.")
    );
    // Its steps are told as they go.
    let step = local
        .wait("a step of the install", |state| {
            let job = state.engines[2].job.clone()?;
            (job.kind == LocalJobKind::Install && job.step.contains("vLLM")).then_some(job.step)
        })
        .await;
    assert!(step.contains("vLLM"), "{step}");

    client.local_cancel("vllm").await.expect("stopping it");
    let vllm = local.idle("vllm").await;
    assert_eq!(vllm.installed, None);
    // Stopped by the person: nothing to report.
    assert_eq!(vllm.error, None);

    // And it installs when asked again.
    let vllm = local.install("vllm").await;
    assert_eq!(
        vllm.installed.map(|i| i.version).as_deref(),
        Some(standins::VLLM_VERSION)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ollama_started_outside_harlo_is_in_the_model_menu_from_the_start() {
    let world = World::start();
    let ports = standins::free_ports();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let has = scratch.path().join("models");
    std::fs::write(&has, "qwen3:8b\n").expect("its models");
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fake-engine.py");
    let mut outside = std::process::Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(["--kind", "ollama", "--port", &ports.to_string(), "--state"])
        .arg(&has)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("the stand-in Ollama");
    let started = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", ports)).is_err() {
        assert!(started.elapsed() < WAIT, "the stand-in never listened");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Nobody opens Settings: the server finds it as it starts.
    let env = world.env(&standins::big_computer(), ports);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let sandbox = Sandbox::start_with_env(&env).await;
    let client = sandbox.client();
    let project = sandbox.project().to_string_lossy().into_owned();
    let ollama = || async {
        client
            .models(&project)
            .await
            .expect("the models")
            .into_iter()
            .filter(|m| m.provider_id == "ollama")
            .map(|m| m.id)
            .collect::<Vec<_>>()
    };
    let started = Instant::now();
    while ollama().await.is_empty() {
        assert!(started.elapsed() < WAIT, "its models never came");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(ollama().await, ["qwen3:8b"]);
    let state = client
        .local_models()
        .await
        .expect("the state")
        .expect("a server that runs models");
    assert_eq!(state.engines[0].server.state, LocalServerState::Elsewhere);

    // It isn't Harlo's to stop; when it goes, its models go with it.
    outside.kill().expect("stopped");
    outside.wait().expect("ended");
    let started = Instant::now();
    while !ollama().await.is_empty() {
        assert!(started.elapsed() < WAIT, "its models never left");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
