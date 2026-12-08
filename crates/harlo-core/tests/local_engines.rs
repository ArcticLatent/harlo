//! The engines beyond Ollama and llama.cpp, against stand-ins: where each
//! one's release comes from, vLLM installed by `uv` and Strata by its own
//! installer, the models each is offered and how their files are fetched,
//! how each server is started, and that a server stops whole.

// Rust guideline compliant 2026-10-09

mod standins;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use harlo_core::download::Download;
use harlo_core::local_models::{
    Build, Card, Computer, Engine, Engines, Install, Installed, Launch, ModelFiles, Offer,
    Platform, Served, Serving, Sources, Suit, answers, fetch_all, free_port, log_status,
    ninfer_build_serves, offers, served, stop_group,
};
use serde_json::Value;
use standins::World;

/// A Linux computer with this one's kind of processor: the engines
/// installed here are Linux ones' stand-ins, whatever runs the tests.
fn linux() -> Platform {
    Platform {
        mac: false,
        ..Platform::this()
    }
}

/// A computer with the card `name` of `vram` GB and `ram` GB of memory.
fn computer(name: &str, vram: f64, compute: &str, ram: f64) -> Computer {
    Computer::with_card(
        Some(Card {
            name: name.to_owned(),
            vram_gb: vram,
            compute: compute.to_owned(),
        }),
        ram,
        615,
    )
}

/// A computer every engine's models fit: an RTX 5090 and 96 GB.
fn big() -> Computer {
    computer("NVIDIA GeForce RTX 5090", 32.0, "12.0", 96.0)
}

/// Installs `engine`'s newest release from `world` into `folder`; gives
/// the steps it went through.
async fn install(world: &World, folder: &Path, engine: Engine) -> (Vec<Install>, Installed) {
    let engines = Engines::new(folder, Sources::at(&world.base)).on(linux());
    let release = engines
        .latest(engine, Build::Cuda { cuda13: true })
        .await
        .expect("a release");
    let steps: Vec<Install> = engines.install(engine, release).collect().await;
    let Some(Install::Done(Ok(installed))) = steps.last().cloned() else {
        panic!("installed, not {steps:?}");
    };
    (steps, installed)
}

/// The names of the steps in `steps` beyond downloading and unpacking.
fn named(steps: &[Install]) -> Vec<String> {
    let mut names: Vec<String> = steps
        .iter()
        .filter_map(|step| match step {
            Install::Step { what, .. } => Some(what.clone()),
            _ => None,
        })
        .collect();
    names.dedup();
    names
}

/// The offer called `id` among `offers`.
fn offer<'a>(offers: &'a [Offer], id: &str) -> &'a Offer {
    offers
        .iter()
        .find(|offer| offer.id == id)
        .unwrap_or_else(|| panic!("{id} among {offers:?}"))
}

/// Gets `offer`'s files for `engine` into `files`.
async fn get(files: &ModelFiles, engine: Engine, offer: &Offer) {
    let fetches = files.fetches(engine, offer).await.expect("its files");
    let steps: Vec<Download> = fetch_all(fetches).collect().await;
    assert_eq!(steps.last(), Some(&Download::Done(Ok(()))), "{steps:?}");
    files.mark_whole(offer);
}

/// What `offer` is served as by `engine`, from `files`.
fn serving(files: &ModelFiles, engine: Engine, offer: &Offer) -> Serving {
    Serving {
        model: offer.id.clone(),
        title: offer.title.clone(),
        served_as: offer.served_as(engine),
        path: files.path(engine, offer),
        repo: offer.repo.clone(),
        family: offer.family.clone(),
        fitting: offer.context,
    }
}

/// Waits until `engine`'s server on `port` answers.
async fn until_up(engine: Engine, port: u16, log: &Path) {
    let started = Instant::now();
    while !answers(engine, port).await {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "{} never answered: {}",
            engine.name(),
            std::fs::read_to_string(log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// How the stand-in server on `port` was started.
async fn started_as(port: u16) -> Value {
    reqwest::get(format!("http://127.0.0.1:{port}/args"))
        .await
        .expect("the server")
        .json()
        .await
        .expect("its answer")
}

#[tokio::test]
async fn each_engines_newest_release_is_read_from_where_it_comes() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let engines = Engines::new(scratch.path(), Sources::at(&world.base)).on(linux());
    let build = Build::Cuda { cuda13: true };

    // vLLM's version is PyPI's; what downloads is `uv`, checked.
    let vllm = engines.latest(Engine::Vllm, build).await.expect("vLLM");
    assert_eq!(vllm.version, standins::VLLM_VERSION);
    assert_eq!(vllm.assets.len(), 1);
    assert!(vllm.assets[0].name.starts_with("uv-"), "{vllm:?}");
    assert!(vllm.assets[0].sha256.is_some());

    // Strata's installer has its checksum in a file beside it.
    let strata = engines.latest(Engine::Strata, build).await.expect("Strata");
    assert_eq!(strata.version, standins::STRATA_VERSION);
    assert_eq!(strata.assets[0].name, "install.sh");
    assert_eq!(strata.assets[0].sha256.as_ref().map(String::len), Some(64));

    // Basalt is its source at the release, NInfer at its last commit.
    let basalt = engines.latest(Engine::Basalt, build).await.expect("Basalt");
    assert_eq!(basalt.version, standins::BASALT_VERSION);
    assert!(
        basalt.assets[0]
            .url
            .ends_with("/codeload/jesdga95/basalt/tar.gz/refs/tags/v0.3.0"),
        "{basalt:?}"
    );
    let ninfer = engines.latest(Engine::Ninfer, build).await.expect("NInfer");
    assert_eq!(ninfer.version, standins::NINFER_VERSION);
    assert!(
        ninfer.assets[0].url.ends_with(standins::NINFER_COMMIT),
        "{ninfer:?}"
    );
    // Any other commit is an update; the same one isn't.
    assert!(Engine::Ninfer.updates(&ninfer.version, "20261001-aaaaaaaa"));
    assert!(!Engine::Ninfer.updates(&ninfer.version, standins::NINFER_VERSION));
    assert!(Engine::Vllm.updates("0.99.1", "0.13.6"));
}

#[tokio::test]
async fn vllm_installs_with_uv_into_a_python_of_its_own() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (steps, installed) = install(&world, scratch.path(), Engine::Vllm).await;
    assert_eq!(installed.version, standins::VLLM_VERSION);
    assert!(installed.own);
    assert!(installed.program.ends_with("vllm/env/bin/vllm"));
    assert_eq!(
        named(&steps),
        [
            "Setting up Python for vLLM",
            "Installing vLLM and PyTorch (several GB)",
            "Fetching vLLM's GPU kernels",
        ]
    );
    // It's found again as installed, and the download is gone.
    let engines = Engines::new(scratch.path(), Sources::at(&world.base)).on(linux());
    assert_eq!(engines.own(Engine::Vllm), Some(installed));
    assert!(!scratch.path().join("vllm/downloads").exists());
    assert!(!scratch.path().join("vllm/cache").exists());
}

#[tokio::test]
async fn strata_installs_with_its_own_installer_into_the_home_folder() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (steps, installed) = install(&world, scratch.path(), Engine::Strata).await;
    assert_eq!(installed.version, standins::STRATA_VERSION);
    // The folder that stands for the home folder, never the real one.
    assert_eq!(
        installed.program,
        scratch.path().join("home/.local/bin/strata")
    );
    assert_eq!(named(&steps), ["Running Strata's installer"]);
    let engines = Engines::new(scratch.path(), Sources::at(&world.base)).on(linux());
    assert_eq!(engines.own(Engine::Strata), Some(installed));
}

#[tokio::test]
async fn an_installer_that_isnt_the_one_listed_is_refused() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let engines = Engines::new(scratch.path(), Sources::at(&world.base)).on(linux());
    let mut release = engines
        .latest(Engine::Strata, Build::Cpu)
        .await
        .expect("a release");
    release.assets[0].sha256 = Some("00".repeat(32));
    let steps: Vec<Install> = engines.install(Engine::Strata, release).collect().await;
    let Some(Install::Done(Err(why))) = steps.last() else {
        panic!("refused, not {steps:?}");
    };
    assert!(why.contains("damaged"), "{why}");
    assert!(!scratch.path().join("home/.local/bin/strata").exists());
    assert!(engines.own(Engine::Strata).is_none());
}

#[tokio::test]
async fn each_engine_is_offered_the_models_it_can_serve() {
    let world = World::start();
    let sources = Sources::at(&world.base);
    let big = big();

    // Strata's are its own list, by the memory each needs.
    let strata = offers(Engine::Strata, &big, &sources, "")
        .await
        .expect("Strata's");
    assert!(strata.iter().any(|o| o.family == "qwen"), "{strata:?}");
    assert!(
        strata.iter().any(|o| o.family == "deepseek41"),
        "{strata:?}"
    );
    assert!(strata.iter().all(|o| o.fits));
    let small = computer("NVIDIA GeForce RTX 5070", 12.0, "12.0", 32.0);
    let fewer = offers(Engine::Strata, &small, &sources, "")
        .await
        .expect("Strata's");
    assert!(fewer.len() < strata.len(), "{fewer:?}");

    // Basalt's are the packs in the newest format, the smallest first.
    let basalt = offers(Engine::Basalt, &big, &sources, "")
        .await
        .expect("Basalt's");
    let files: Vec<&str> = basalt.iter().map(|o| o.file.as_str()).collect();
    assert_eq!(
        files,
        [standins::BASALT_PACK, "Qwen3.8-FN-GSQ-RCO-IQ4_XS_v2.basalt"]
    );
    assert_eq!(basalt[0].title, "Qwen3.8-Flash-Next GSQ-RCO-IQ3_S");
    assert_eq!(
        basalt[0].served_as(Engine::Basalt),
        "Qwen3.8-FN-GSQ-RCO-IQ3_S"
    );

    // NInfer's are its author's, without the one for linked computers.
    let ninfer = offers(Engine::Ninfer, &big, &sources, "")
        .await
        .expect("NInfer's");
    let mut ninfer = ninfer;
    assert_eq!(ninfer.len(), 2, "{ninfer:?}");
    assert_eq!(ninfer[0].id, standins::NINFER_REPO);
    assert_eq!(ninfer[0].title, "Qwen3.8-27B-NVFP4");
    assert_eq!(ninfer[0].bytes, 3900);
    assert!(ninfer[1].fits, "nothing says it isn't served yet");

    // A build serves the models its source has cards for: one published
    // since is marked, and goes last.
    let build = tempfile::tempdir().expect("a scratch folder");
    let program = build.path().join("build/release/apps/ninfer-serve");
    std::fs::create_dir_all(build.path().join("model-cards/Qwen3.8-27B-nvfp4-NInfer"))
        .expect("a card");
    ninfer.reverse();
    ninfer_build_serves(&mut ninfer, &program);
    assert_eq!(ninfer[0].id, standins::NINFER_REPO);
    assert!(ninfer[0].fits);
    assert_eq!(ninfer[1].id, standins::NINFER_LATER_REPO);
    assert!(!ninfer[1].fits);
    assert!(
        ninfer[1]
            .about
            .ends_with("not served by the NInfer build installed"),
        "{}",
        ninfer[1].about
    );
    // An older build's source has no cards: nothing is known, so nothing
    // is marked.
    let bare = tempfile::tempdir().expect("a scratch folder");
    let mut all = offers(Engine::Ninfer, &big, &sources, "")
        .await
        .expect("NInfer's");
    ninfer_build_serves(&mut all, &bare.path().join("build/apps/ninfer-serve"));
    assert!(all.iter().all(|offer| offer.fits));

    // vLLM's are the open repositories that fit the card; a search finds
    // others, fitting or not.
    let vllm = offers(Engine::Vllm, &big, &sources, "")
        .await
        .expect("vLLM's");
    let ids: Vec<&str> = vllm.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, [standins::VLLM_REPO]);
    assert_eq!(vllm[0].family, "qwen3");
    assert!(vllm[0].about.contains("16.0 GB"), "{}", vllm[0].about);
    let found = offers(Engine::Vllm, &big, &sources, "tiny chat")
        .await
        .expect("a search");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].id, standins::VLLM_SEARCHED);
    let huge = offers(Engine::Vllm, &big, &sources, "huge")
        .await
        .expect("a search");
    assert!(!huge[0].fits);
    assert!(huge[0].about.contains("too big"), "{}", huge[0].about);
}

#[tokio::test]
async fn a_models_files_are_fetched_as_its_engine_needs_them() {
    let world = World::start();
    let sources = Sources::at(&world.base);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let files = ModelFiles::new(scratch.path(), &sources.hub);
    let big = big();

    // A pack is one file.
    let basalt = offers(Engine::Basalt, &big, &sources, "")
        .await
        .expect("Basalt's");
    let pack = offer(&basalt, standins::BASALT_PACK);
    assert!(!files.have(Engine::Basalt, pack));
    get(&files, Engine::Basalt, pack).await;
    assert!(files.have(Engine::Basalt, pack));
    let folder = scratch.path().join("jesdga__Qwen3.8-Flash-Next-Basalt");
    assert_eq!(
        files.path(Engine::Basalt, pack),
        Some(folder.join(standins::BASALT_PACK))
    );
    // Its other pack isn't here for having the first.
    assert!(!files.have(Engine::Basalt, &basalt[1]));

    // NInfer's model is its entry file and the parts beside it.
    let ninfer = offers(Engine::Ninfer, &big, &sources, "")
        .await
        .expect("NInfer's");
    get(&files, Engine::Ninfer, &ninfer[0]).await;
    let folder = scratch.path().join("neroued__Qwen3.8-27B-nvfp4-NInfer");
    assert!(folder.join("qwen3.8-27b-nvfp4.ninfer.part-0001").is_file());
    assert!(!folder.join("README.md").exists());
    assert_eq!(
        files.path(Engine::Ninfer, &ninfer[0]),
        Some(folder.join("qwen3.8-27b-nvfp4.ninfer"))
    );
    assert!(files.have(Engine::Ninfer, &ninfer[0]));

    // vLLM's is the repository's weights, config and tokenizer: not its
    // other formats.
    let vllm = offers(Engine::Vllm, &big, &sources, "")
        .await
        .expect("vLLM's");
    get(&files, Engine::Vllm, &vllm[0]).await;
    let folder = scratch.path().join("Qwen__Qwen3-8B");
    for name in [
        "config.json",
        "tokenizer.json",
        "model-00001-of-00002.safetensors",
        "model-00002-of-00002.safetensors",
    ] {
        assert!(folder.join(name).is_file(), "{name}");
    }
    assert!(!folder.join("onnx").exists());
    assert!(!folder.join("README.md").exists());
    assert_eq!(files.path(Engine::Vllm, &vllm[0]), Some(folder.clone()));
    assert!(files.have(Engine::Vllm, &vllm[0]));

    // A folder an earlier Harlo filled has no mark, and counts when
    // nothing in it is half downloaded.
    std::fs::remove_file(folder.join(".complete")).expect("the mark");
    assert!(files.have(Engine::Vllm, &vllm[0]));
    std::fs::write(folder.join("model-00002-of-00002.safetensors.part"), "x").expect("a part");
    assert!(!files.have(Engine::Vllm, &vllm[0]));
}

#[test]
fn engines_an_earlier_harlo_installed_are_found_as_they_were_left() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let root = scratch.path();
    // A program in the folder an earlier Harlo made for it, which kept no
    // note of which version is in use.
    let put = |path: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
        std::fs::write(&file, "#!/bin/sh\n").expect("the program");
        file
    };
    put("llamacpp/b9000/llama-b9000/llama-server");
    let llama = put("llamacpp/b10000/llama-b10000/llama-server");
    let ollama = put("ollama/v0.9.6/bin/ollama");
    // One whose unpacking was cut short is no install.
    put("ollama/v0.10.0.unpacking/bin/ollama");
    let basalt = put("basalt/0.4.2/basalt-0.4.2/bin/basalt");
    let ninfer =
        put("ninfer/20261001-abc1234/ninfer-abc1234/build/rtx5090-release/apps/ninfer-serve");
    let vllm = put("vllm/env/bin/vllm");
    std::fs::create_dir_all(
        root.join("vllm/env/lib/python3.12/site-packages/vllm-0.30.1.dist-info"),
    )
    .expect("its package");

    let engines = Engines::new(root, Sources::default());
    let found = |engine: Engine| {
        let installed = engines.installed(engine).expect("found");
        assert!(installed.own, "{engine:?} is Harlo's own");
        (installed.version, installed.program)
    };
    // The newest by its numbers, not by its name's letters.
    assert_eq!(found(Engine::LlamaCpp), ("b10000".to_owned(), llama));
    assert_eq!(found(Engine::Ollama), ("0.9.6".to_owned(), ollama));
    assert_eq!(found(Engine::Basalt), ("0.4.2".to_owned(), basalt));
    assert_eq!(
        found(Engine::Ninfer),
        ("20261001-abc1234".to_owned(), ninfer)
    );
    assert_eq!(found(Engine::Vllm), ("0.30.1".to_owned(), vllm));
    // Strata's own installer keeps it; an earlier Harlo kept nothing of it.
    assert_eq!(engines.installed(Engine::Strata), None);
}

/// What a model is served as, for [`Launch::plan`]: of `family`, at `path`.
fn served_at(family: &str, path: &Path) -> Serving {
    Serving {
        model: "iq3".to_owned(),
        title: "A model".to_owned(),
        served_as: "a-model".to_owned(),
        path: Some(path.to_owned()),
        repo: "Qwen/Qwen3-8B".to_owned(),
        family: family.to_owned(),
        fitting: 8192,
    }
}

/// How `engine` is started on port 9000 with `serving` and `context`, its
/// settings files going to `settings`.
fn plan(
    engine: Engine,
    serving: Option<&Serving>,
    context: u32,
    settings: &Path,
) -> Result<Launch, String> {
    Launch::plan(
        engine,
        Path::new("/engines/program"),
        9000,
        serving,
        context,
        settings,
    )
}

/// `launch`'s arguments in a line.
fn line(launch: &Launch) -> String {
    launch.args.join(" ")
}

/// What `launch` sets `name` to in its server's environment.
fn env(launch: &Launch, name: &str) -> Option<String> {
    launch
        .env
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, value)| value.clone())
}

#[test]
fn ollama_llama_cpp_and_vllm_are_started_the_way_each_asks() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let settings = scratch.path().join("servers");
    let model = scratch.path().join("model");
    std::fs::create_dir_all(&model).expect("a model folder");
    let plan =
        |engine, serving: Option<&Serving>, context| plan(engine, serving, context, &settings);

    // Ollama serves all it has; a context is its own setting.
    let ollama = plan(Engine::Ollama, None, 32_768).expect("Ollama");
    assert_eq!(line(&ollama), "serve");
    assert_eq!(
        env(&ollama, "OLLAMA_HOST").as_deref(),
        Some("127.0.0.1:9000")
    );
    assert_eq!(
        env(&ollama, "OLLAMA_CONTEXT_LENGTH").as_deref(),
        Some("32768")
    );
    assert_eq!(
        env(
            &plan(Engine::Ollama, None, 0).expect("Ollama"),
            "OLLAMA_CONTEXT_LENGTH"
        ),
        None
    );

    // llama.cpp gets the context that fits unless one is chosen.
    let llama = plan(Engine::LlamaCpp, Some(&served_at("", &model)), 0).expect("llama.cpp");
    assert_eq!(
        line(&llama),
        format!(
            "--model {} --host 127.0.0.1 --port 9000 --jinja --alias a-model \
             --n-gpu-layers 999 --ctx-size 8192",
            model.display()
        )
    );

    // vLLM reads the family from the model's own config, and never asks
    // the network for what is in the folder.
    std::fs::write(model.join("config.json"), r#"{"model_type":"qwen3"}"#).expect("a config");
    let vllm = plan(Engine::Vllm, Some(&served_at("llama", &model)), 0).expect("vLLM");
    assert_eq!(
        line(&vllm),
        format!(
            "serve {} --served-model-name a-model --host 127.0.0.1 --port 9000 \
             --max-model-len auto --gpu-memory-utilization 0.90 --enable-auto-tool-choice \
             --tool-call-parser hermes --reasoning-parser qwen3",
            model.display()
        )
    );
    assert_eq!(env(&vllm, "HF_HUB_OFFLINE").as_deref(), Some("1"));
    assert_eq!(env(&vllm, "VLLM_NO_USAGE_STATS").as_deref(), Some("1"));
    let sized = plan(Engine::Vllm, Some(&served_at("llama", &model)), 65_536).expect("vLLM");
    assert!(line(&sized).contains("--max-model-len 65536"));

    // A model is needed where the engine serves one.
    let none = plan(Engine::Vllm, None, 0).expect_err("no model");
    assert!(none.contains("Choose a model"), "{none}");
}

#[test]
fn strata_basalt_and_ninfer_are_started_the_way_each_asks() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let settings = scratch.path().join("servers");
    let model = scratch.path().join("model");
    std::fs::create_dir_all(&model).expect("a model folder");
    let plan =
        |engine, serving: Option<&Serving>, context| plan(engine, serving, context, &settings);

    // Strata's launcher gets the model by name; only its DeepSeek sets
    // take a context, and its own command stops it.
    let qwen = plan(Engine::Strata, Some(&served_at("qwen", &model)), 131_072).expect("Strata");
    assert_eq!(
        line(&qwen),
        "launch --family qwen --model iq3 --port 9000 --access local --no-api-key --yes --no-tui"
    );
    assert_eq!(
        qwen.stop.as_ref().map(|s| s.join(" ")).as_deref(),
        Some("launch --stop")
    );
    let deepseek = plan(
        Engine::Strata,
        Some(&served_at("deepseek41", &model)),
        131_072,
    )
    .expect("Strata");
    assert!(line(&deepseek).contains("--model iq3 --context 131072 --port 9000"));

    // Basalt and NInfer read a settings file written for the port.
    let pack = scratch.path().join("pack.basalt");
    std::fs::write(
        &pack,
        [b"BASALTMF".as_slice(), &2_u32.to_le_bytes()].concat(),
    )
    .expect("a pack");
    let basalt = plan(Engine::Basalt, Some(&served_at("", &pack)), 131_072).expect("Basalt");
    let file = settings.join("basalt-9000.json");
    assert_eq!(line(&basalt), format!("serve --config {}", file.display()));
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("the settings")).expect("JSON");
    assert_eq!(written["server"]["model"], pack.to_string_lossy().as_ref());
    assert_eq!(written["server"]["host"], "127.0.0.1");
    assert_eq!(written["server"]["port"], 9000);
    assert_eq!(written["server"]["alias"], "a-model");
    assert_eq!(written["engine"]["max-context"], 131_072);
    assert_eq!(written["engine"]["kv"], "int8");

    let ninfer = plan(Engine::Ninfer, Some(&served_at("", &pack)), 0).expect("NInfer");
    let file = settings.join("ninfer-9000.toml");
    assert_eq!(line(&ninfer), format!("--config {}", file.display()));
    let written = std::fs::read_to_string(&file).expect("the settings");
    for expected in [
        format!("path = \"{}\"", pack.display()),
        "max_context = 65536".to_owned(),
        "kv_dtype = \"fp8\"".to_owned(),
        "host = \"127.0.0.1\"".to_owned(),
        "port = 9000".to_owned(),
        "model_id = \"a-model\"".to_owned(),
    ] {
        assert!(written.contains(&expected), "{expected} in {written}");
    }

    // The model must be here.
    let missing: PathBuf = scratch.path().join("gone");
    let gone = plan(Engine::Ninfer, Some(&served_at("", &missing)), 0).expect_err("no file");
    assert_eq!(gone, "Get the model first.");
}

#[test]
fn a_pack_in_another_format_than_the_build_reads_is_refused() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    // A build keeps the format it reads in its tools.
    let program = scratch.path().join("basalt-0.3.0/bin/basalt");
    std::fs::create_dir_all(scratch.path().join("basalt-0.3.0/tools")).expect("its tools");
    std::fs::write(
        scratch.path().join("basalt-0.3.0/tools/model_file.py"),
        "import struct\nVERSION = 2\n",
    )
    .expect("the reader");
    let pack = |version: u32| {
        let path = scratch.path().join(format!("pack-{version}.basalt"));
        std::fs::write(
            &path,
            [b"BASALTMF".as_slice(), &version.to_le_bytes()].concat(),
        )
        .expect("a pack");
        Serving {
            served_as: "pack".to_owned(),
            path: Some(path),
            ..Serving::default()
        }
    };
    let settings = scratch.path().join("servers");
    let plan = |serving: &Serving| {
        Launch::plan(Engine::Basalt, &program, 9000, Some(serving), 0, &settings)
    };
    plan(&pack(2)).expect("a pack of the build's format");
    let why = plan(&pack(1)).expect_err("an older pack");
    assert!(why.contains("format 1") && why.contains("reads 2"), "{why}");

    // A build that numbers its settings takes its models as a list; this
    // one, from before, got the model among the server's settings.
    let read = || -> Value {
        let text = std::fs::read_to_string(settings.join("basalt-9000.json")).expect("settings");
        serde_json::from_str(&text).expect("JSON")
    };
    assert_eq!(read()["server"]["alias"], "pack");
    assert_eq!(read()["version"], Value::Null);
    std::fs::create_dir_all(scratch.path().join("basalt-0.3.0/serve")).expect("its server");
    std::fs::write(
        scratch.path().join("basalt-0.3.0/serve/config.py"),
        "import argparse\nCONFIG_VERSION = 2    # the config file's \"version\"\n",
    )
    .expect("its settings reader");
    plan(&pack(2)).expect("the same pack");
    let written = read();
    assert_eq!(written["version"], 2);
    assert_eq!(written["models"][0]["alias"], "pack");
    assert_eq!(written["models"][0]["kv"], "int8");
    assert_eq!(written["models"][0]["max-context"], 65_536);
    assert_eq!(written["server"]["port"], 9000);
    assert_eq!(written["server"]["alias"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_runs_in_a_group_of_its_own_and_stops_whole() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (_, installed) = install(&world, &scratch.path().join("engines"), Engine::Vllm).await;
    let sources = Sources::at(&world.base);
    let files = ModelFiles::new(scratch.path().join("models"), &sources.hub);
    let vllm = offers(Engine::Vllm, &big(), &sources, "")
        .await
        .expect("vLLM's");
    get(&files, Engine::Vllm, &vllm[0]).await;

    let port = free_port(20_000);
    let log = scratch.path().join("logs/vllm.log");
    let launch = Launch::plan(
        Engine::Vllm,
        &installed.program,
        port,
        Some(&serving(&files, Engine::Vllm, &vllm[0])),
        32_768,
        &scratch.path().join("servers"),
    )
    .expect("a plan");
    let mut child = launch.start(&log).expect("started");
    let pid = child.id().expect("its process");
    until_up(Engine::Vllm, port, &log).await;

    // It serves the model under the repository's name, with its context.
    assert_eq!(
        served(Engine::Vllm, port).await,
        [Served {
            id: "Qwen3-8B".to_owned(),
            context: Some(32_768),
        }]
    );
    let was = started_as(port).await;
    let line = was["was"].as_str().expect("its command line");
    assert!(line.contains("--tool-call-parser hermes"), "{line}");
    assert_eq!(was["env"]["HF_HUB_OFFLINE"], "1");
    // What it says while it runs is in its log.
    assert!(log_status(&log).is_some_and(|s| s.line.contains("serving Qwen3-8B")));

    stop_group(pid).await;
    let _ = child.wait().await;
    assert!(!answers(Engine::Vllm, port).await);
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn strata_starts_its_server_apart_and_stops_it_with_its_own_command() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (_, installed) = install(&world, scratch.path(), Engine::Strata).await;
    let strata = offers(Engine::Strata, &big(), &Sources::at(&world.base), "")
        .await
        .expect("Strata's");
    let qwen = strata.iter().find(|o| o.family == "qwen").expect("a Qwen");
    let port = free_port(21_000);
    let log = scratch.path().join("strata.log");
    let serving = Serving {
        model: qwen.id.clone(),
        family: qwen.family.clone(),
        ..Serving::default()
    };
    let launch = Launch::plan(
        Engine::Strata,
        &installed.program,
        port,
        Some(&serving),
        0,
        &scratch.path().join("servers"),
    )
    .expect("a plan");
    // Its installer and launcher use the folder that stands for home.
    let mut launch = launch;
    launch.env.push((
        "HOME".to_owned(),
        scratch.path().join("home").to_string_lossy().into_owned(),
    ));
    let mut child = launch.start(&log).expect("started");
    // The launcher ends once the server is on its way; the server stays.
    let status = child.wait().await.expect("the launcher");
    assert!(status.success());
    until_up(Engine::Strata, port, &log).await;
    let said = log_status(&log).expect("what the launcher said");
    assert!(said.line.contains("Strata is serving"), "{said:?}");
    let models = served(Engine::Strata, port).await;
    assert_eq!(models.len(), 1, "{models:?}");
    assert!(models[0].id.starts_with("strata-qwen-"), "{models:?}");

    launch.stop().await;
    let started = Instant::now();
    while answers(Engine::Strata, port).await {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "it never stopped"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A Mac with an Apple processor and `ram` GB of memory, whatever
/// computer this runs on.
fn mac(ram: f64) -> Computer {
    use llmfit_core::hardware::{GpuBackend, SystemSpecs};

    let mut specs = SystemSpecs::detect()
        .with_ram_override(ram)
        .with_gpu_memory_override(ram);
    specs.has_gpu = true;
    specs.gpu_name = Some("Apple M4 Max".to_owned());
    specs.backend = GpuBackend::Metal;
    let mut computer = Computer::from_specs(specs, None);
    computer.mac = true;
    computer.arm = true;
    computer
}

#[test]
fn a_mac_runs_the_engines_that_have_a_build_for_it() {
    let mac = mac(64.0);
    assert_eq!(mac.build, Build::Metal);
    assert_eq!(
        mac.gpu_words(),
        "Apple M4 Max · shares the computer's memory"
    );
    assert_eq!(Engine::Ollama.suits(&mac), Suit::Yes);
    assert_eq!(Engine::LlamaCpp.suits(&mac), Suit::Yes);
    // vLLM has a version for Apple's processors, and no other Mac's.
    assert_eq!(Engine::Vllm.suits(&mac), Suit::Yes);
    let mut intel = mac.clone();
    intel.maker = harlo_core::local_models::Maker::None;
    assert_eq!(
        Engine::Vllm.suits(&intel).why(),
        "Needs a Mac with an Apple processor."
    );
    // The others aren't listed there: Harlo sets them up on PCs.
    let listed: Vec<Engine> = Engine::ALL
        .into_iter()
        .filter(|engine| engine.listed(mac.mac))
        .collect();
    assert_eq!(
        listed,
        [Engine::Ollama, Engine::LlamaCpp, Engine::Vllm, Engine::Mlx]
    );
    // MLX is a Mac's alone; a PC lists every other.
    assert_eq!(Engine::Mlx.suits(&mac), Suit::Yes);
    assert_eq!(
        Engine::Mlx.suits(&big()).why(),
        "MLX runs on a Mac with an Apple processor."
    );
    assert!(
        Engine::ALL
            .into_iter()
            .all(|engine| engine.listed(false) == (engine != Engine::Mlx))
    );
    let strata = Engine::Strata.suits(&mac);
    assert_eq!(strata.why(), "Harlo doesn't set Strata up on a Mac.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_macs_vllm_installs_from_its_own_packages_and_is_offered_mlx_models() {
    let world = World::start();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let apple = Platform {
        mac: true,
        arm: true,
    };
    let engines = Engines::new(scratch.path().join("engines"), Sources::at(&world.base)).on(apple);
    // `uv`, the vLLM its Mac version names, and that version: which is
    // the one that counts.
    let release = engines
        .latest(Engine::Vllm, Build::Metal)
        .await
        .expect("a release");
    assert_eq!(release.version, standins::VLLM_MAC_VERSION);
    let names: Vec<&str> = release.assets.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "uv-aarch64-apple-darwin.tar.gz".to_owned(),
            format!(
                "vllm-{}+cpu-cp38-abi3-macosx_11_0_arm64.whl",
                standins::VLLM_MAC_CORE
            ),
            format!(
                "vllm_metal-{}-cp312-cp312-macosx_15_0_arm64.whl",
                standins::VLLM_MAC_VERSION
            ),
        ]
    );
    let steps: Vec<Install> = engines.install(Engine::Vllm, release).collect().await;
    let Some(Install::Done(Ok(installed))) = steps.last().cloned() else {
        panic!("installed, not {steps:?}");
    };
    assert_eq!(installed.version, standins::VLLM_MAC_VERSION);
    assert!(named(&steps).contains(&"Installing vLLM for Apple's processors".to_owned()));
    // A Mac with another processor has none.
    let intel = Engines::new(scratch.path().join("intel"), Sources::at(&world.base)).on(Platform {
        mac: true,
        arm: false,
    });
    let why = intel
        .latest(Engine::Vllm, Build::Cpu)
        .await
        .expect_err("none for it");
    assert!(why.contains("Apple processor"), "{why}");

    // Its models are MLX's, by the size of their files.
    let sources = Sources::at(&world.base);
    let offered = offers(Engine::Vllm, &mac(64.0), &sources, "")
        .await
        .expect("its models");
    let ids: Vec<&str> = offered.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, [standins::VLLM_MAC_REPO]);
    assert!(offered[0].bytes > 0 && offered[0].fits);
    assert!(
        offered[0].about.contains("fits in memory"),
        "{}",
        offered[0].about
    );
    // One that embeds text isn't offered, searched for or not.
    let embedding = offers(Engine::Vllm, &mac(64.0), &sources, "embedding")
        .await
        .expect("a search");
    assert_eq!(embedding, []);
}

#[test]
fn each_engine_suits_the_computers_it_runs_on() {
    let big = big();
    assert_eq!(Engine::Vllm.suits(&big), Suit::Yes);
    assert_eq!(Engine::Strata.suits(&big), Suit::Yes);
    assert_eq!(Engine::LlamaCpp.suits(&big), Suit::Yes);

    // An older card: vLLM needs Turing or newer, Basalt Blackwell, NInfer
    // an RTX 5090.
    let old = computer("NVIDIA GeForce GTX 1080 Ti", 11.0, "6.1", 32.0);
    assert!(!Engine::Vllm.suits(&old).runs());
    assert!(Engine::Vllm.suits(&old).why().contains("RTX 20"));
    assert!(!Engine::Strata.suits(&old).runs());
    assert!(Engine::Basalt.suits(&old).why().contains("Blackwell"));
    assert!(Engine::Ninfer.suits(&old).why().contains("RTX 5090"));

    // A small card runs vLLM with a warning.
    let small = computer("NVIDIA GeForce RTX 3050", 6.0, "8.6", 32.0);
    assert!(matches!(Engine::Vllm.suits(&small), Suit::Careful(_)));

    // Another Blackwell card isn't NInfer's.
    let other = computer("NVIDIA GeForce RTX 5080", 16.0, "12.0", 64.0);
    assert!(Engine::Ninfer.suits(&other).why().contains("RTX 5090"));

    // No card at all: the two that run on a processor, with a warning.
    let none = Computer::with_card(None, 16.0, 0);
    assert!(matches!(Engine::Ollama.suits(&none), Suit::Careful(_)));
    assert!(!Engine::Vllm.suits(&none).runs());
    assert!(!Engine::Strata.suits(&none).runs());
    assert!(!Engine::Basalt.suits(&none).runs());
}

/// Keeps the stand-in sites and tools up for a hands-on look at the real
/// window: prints what a private server's environment needs, a name and
/// its value on each line, then stays for `HARLO_STANDINS_HOLD` seconds.
#[test]
#[ignore = "a helper for driving the real window, not a check"]
fn the_standins_stay_up_for_the_real_window() {
    use std::io::Write as _;

    let world = World::start();
    let ports = standins::free_ports();
    for (name, value) in world.env(&standins::big_computer(), ports) {
        println!("{name}={value}");
    }
    std::io::stdout().flush().expect("printed");
    let hold = std::env::var("HARLO_STANDINS_HOLD")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .unwrap_or(0);
    std::thread::sleep(Duration::from_secs(hold));
}
