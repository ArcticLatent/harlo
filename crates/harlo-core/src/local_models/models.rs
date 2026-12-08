//! The models each engine can serve on a computer, and getting them.
//!
//! Ollama and llama.cpp are offered the models known to work with agents'
//! tools, in the size that fits; Ollama pulls a GGUF from Hugging Face by
//! name, and llama.cpp's file is downloaded. vLLM is offered Hugging Face
//! repositories in their own format, Basalt its packs and `NInfer` its
//! models, all downloaded into `<data>/harlo/models`. Strata has a fixed
//! list and downloads a model itself when it first starts with it.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};

use futures_util::{Stream, StreamExt};
use llmfit_core::fit::{FitLevel, ModelFit};
use llmfit_core::hardware::SystemSpecs;
use llmfit_core::models::ModelDatabase;
use serde_json::{Value, json};

use super::{Computer, Engine, Sources};
use crate::download::{Download, Fetch};

/// The file that marks a model's folder as holding all its files.
const COMPLETE: &str = ".complete";

/// The Hugging Face repository of Basalt's packs.
const BASALT_REPO: &str = "jesdga/Qwen3.8-Flash-Next-Basalt";

/// Who publishes `NInfer`'s models on Hugging Face.
const NINFER_AUTHOR: &str = "neroued";

/// Whose models vLLM is offered when nothing is searched for: families it
/// serves well, and reads the tool calls of.
const VLLM_AUTHORS: [&str; 5] = ["Qwen", "openai", "mistralai", "zai-org", "ibm-granite"];

/// Whose models vLLM on a Mac is offered when nothing is searched for:
/// the community that packs models in MLX's format.
const VLLM_MAC_AUTHOR: &str = "mlx-community";

/// How many of them are looked at for the ones that fit.
const VLLM_MAC_LOOKED_AT: usize = 30;

/// How many are asked for their files' sizes at once.
const VLLM_MAC_ASKED_AT_ONCE: usize = 6;

/// The share of a Mac's memory a vLLM model may take: the rest is for its
/// context, the desktop and the other programs.
const VLLM_MAC_SHARE: f64 = 0.6;

/// How many models vLLM is offered at once.
const VLLM_OFFERED: usize = 12;

/// The share of the card a vLLM model may take, leaving room for its
/// context.
const VLLM_SHARE: f64 = 0.8;

/// The share of the card and RAM together a model split between them may
/// take.
const SPLIT_SHARE: f64 = 0.9;

/// Strata's Qwen3.8-Flash-Next sizes: what Strata calls each, what it's
/// like, and the memory it needs, card and RAM together, in GB.
pub const STRATA_QWEN: [(&str, &str, f64); 5] = [
    ("q2_0", "Fastest, good quality", 38.0),
    ("iq2_xs", "Fast, better quality", 40.0),
    ("iq3_xxs", "Slower, great quality", 47.0),
    ("iq3_s", "Slowest, best quality", 55.0),
    ("coder", "Tuned for code", 30.0),
];

/// Strata's DeepSeek-V4.1-Flash sets: what Strata calls each, its name,
/// what it's like, the memory it needs in GB and its download in GB.
const STRATA_DEEPSEEK: [(&str, &str, &str, f64, f64); 6] = [
    (
        "ist-das-1.75bpw",
        "1.75 BPW",
        "Smallest: fine for code",
        46.0,
        239.0,
    ),
    (
        "ist-das-2.00bpw",
        "2.00 BPW",
        "Good for code and agent work",
        52.0,
        257.0,
    ),
    (
        "ist-das-2.25bpw",
        "2.25 BPW",
        "Closest to the original",
        56.0,
        274.0,
    ),
    ("ud-iq1_s", "UD-IQ1_S", "Unsloth's smallest", 48.0, 241.0),
    (
        "ud-iq1_m",
        "UD-IQ1_M",
        "Unsloth's next, partly 1-bit",
        52.0,
        258.0,
    ),
    (
        "ud-q8_k_xl",
        "UD-Q8_K_XL",
        "For several cards and hundreds of GB",
        318.0,
        508.0,
    ),
];

/// The family Strata's `DeepSeek` sets are launched as.
const STRATA_DEEPSEEK_FAMILY: &str = "deepseek41";

/// Models known to work well with agents' tools, the most capable first,
/// by their name in llmfit's database.
const SUITED: [&str; 11] = [
    "Qwen/Qwen3.6-35B-A3B",
    "Qwen/Qwen3.6-27B",
    "Qwen/Qwen3-Coder-30B-A3B-Instruct",
    "zai-org/GLM-4.7-Flash",
    "openai/gpt-oss-20b",
    "mistralai/Devstral-Small-2-24B-Instruct-2512",
    "google/gemma-4-26B-A4B-it",
    "Qwen/Qwen3.5-9B",
    "google/gemma-4-12B-it",
    "Qwen/Qwen3.5-4B",
    "google/gemma-4-E4B-it",
];

/// How well a model fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// In the graphics card's memory with room to spare.
    Well,
    /// It fits.
    Fits,
    /// Only just; little room for its context.
    Tight,
}

impl Fit {
    /// How Settings says it.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Well => "fits well",
            Self::Fits => "fits",
            Self::Tight => "only just fits",
        }
    }
}

/// A model that suits agents and fits this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// Its short name, such as `Qwen3-Coder-30B-A3B-Instruct`.
    pub title: String,
    /// The Hugging Face repository of its GGUF files.
    pub repo: String,
    /// The quantization that fits best, such as `Q6_K`.
    pub quant: String,
    /// The memory it needs, in GB.
    pub memory_gb: f64,
    /// The context that fits beside it, in tokens.
    pub context: u32,
    /// How well it fits.
    pub fit: Fit,
}

impl Suggestion {
    /// The name Ollama pulls it by.
    #[must_use]
    pub fn ollama_tag(&self) -> String {
        format!("hf.co/{}:{}", self.repo, self.quant)
    }

    /// The model's ID in the server, lower case.
    #[must_use]
    pub fn id(&self) -> String {
        self.title.to_lowercase()
    }
}

/// The suited models that fit `specs`, the most capable first.
#[must_use]
pub fn suggest(specs: &SystemSpecs) -> Vec<Suggestion> {
    let database = ModelDatabase::embedded();
    SUITED
        .iter()
        .filter_map(|name| {
            let model = database.get_all_models().iter().find(|m| m.name == *name)?;
            let source = model.gguf_sources.first()?;
            let fitted = ModelFit::analyze(model, specs);
            let fit = match fitted.fit_level {
                FitLevel::Perfect => Fit::Well,
                FitLevel::Good => Fit::Fits,
                FitLevel::Marginal => Fit::Tight,
                FitLevel::TooTight => return None,
            };
            Some(Suggestion {
                title: name.rsplit('/').next().unwrap_or(name).to_owned(),
                repo: source.repo.clone(),
                quant: fitted.best_quant.clone(),
                memory_gb: fitted.memory_required_gb,
                context: fitted.usable_context,
                fit,
            })
        })
        .collect()
}

/// A model an engine can serve on a computer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Offer {
    /// What tells it from the engine's other models: Ollama's tag, a GGUF
    /// repository and its size, a repository, a pack's file, or the name
    /// Strata knows it by.
    pub id: String,
    /// Its name for people.
    pub title: String,
    /// What to know before getting it: its size and how it fits.
    pub about: String,
    /// Whether it fits the computer.
    pub fits: bool,
    /// Its Hugging Face repository, when it comes from one.
    pub repo: String,
    /// For a GGUF model its quantization, for a pack its file.
    pub file: String,
    /// What it downloads, in bytes, when known.
    pub bytes: u64,
    /// The context that fits beside it, in tokens, when known.
    pub context: u32,
    /// Its family: what vLLM reads its tool calls by, and what Strata
    /// launches it as.
    pub family: String,
}

impl Offer {
    /// The offer of `suggestion` for Ollama or llama.cpp.
    fn suggested(engine: Engine, suggestion: &Suggestion) -> Self {
        Self {
            id: if engine == Engine::Ollama {
                suggestion.ollama_tag()
            } else {
                format!("{}:{}", suggestion.repo, suggestion.quant)
            },
            title: suggestion.title.clone(),
            about: format!(
                "{} · {:.1} GB · {}",
                suggestion.quant,
                suggestion.memory_gb,
                suggestion.fit.words()
            ),
            fits: true,
            repo: suggestion.repo.clone(),
            file: suggestion.quant.clone(),
            bytes: 0,
            context: suggestion.context,
            family: String::new(),
        }
    }

    /// The GGUF model this offers, as llama.cpp's files know it.
    fn suggestion(&self) -> Suggestion {
        Suggestion {
            title: self.title.clone(),
            repo: self.repo.clone(),
            quant: self.file.clone(),
            memory_gb: 0.0,
            context: self.context,
            fit: Fit::Fits,
        }
    }

    /// The name its server lists it under.
    #[must_use]
    pub fn served_as(&self, engine: Engine) -> String {
        match engine {
            Engine::Ollama => self.id.clone(),
            Engine::LlamaCpp => self.title.to_lowercase(),
            Engine::Vllm | Engine::Mlx => name_of(&self.repo).to_owned(),
            Engine::Strata => String::new(),
            Engine::Basalt => self
                .file
                .trim_end_matches(".basalt")
                .trim_end_matches("_v2")
                .to_owned(),
            Engine::Ninfer => ninfer_name(&self.repo),
        }
    }
}

/// The last part of the repository `repo`'s name.
fn name_of(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// A size in bytes as GB, for people.
fn gigabytes(bytes: u64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a size in GB, for people")]
    let gigabytes = bytes as f64 / 1e9;
    gigabytes
}

/// What `url` answers, as JSON.
async fn hub_json(url: &str) -> Result<Value, String> {
    reqwest::Client::builder()
        .user_agent("harlo")
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Couldn't ask Hugging Face: {}", e.without_url()))?
        .json()
        .await
        .map_err(|e| format!("Hugging Face's answer didn't read: {e}"))
}

/// The models `engine` can serve on `computer`, the best first; for vLLM,
/// those matching `search` when it isn't empty.
///
/// # Errors
///
/// When the list comes from Hugging Face and it can't be reached.
pub async fn offers(
    engine: Engine,
    computer: &Computer,
    sources: &Sources,
    search: &str,
) -> Result<Vec<Offer>, String> {
    let vram = computer.vram_gb.unwrap_or(0.0);
    let total = vram + computer.ram_gb;
    match engine {
        Engine::Ollama | Engine::LlamaCpp => Ok(suggest(&computer.specs)
            .iter()
            .map(|s| Offer::suggested(engine, s))
            .collect()),
        Engine::Strata => Ok(strata_offers(total)),
        Engine::Basalt => basalt_offers(&sources.hub, total).await,
        Engine::Ninfer => ninfer_offers(&sources.hub, vram, total).await,
        Engine::Mlx => mlx_offers(&sources.hub, computer.ram_gb, search).await,
        Engine::Vllm if computer.mac => mlx_offers(&sources.hub, computer.ram_gb, search).await,
        Engine::Vllm => vllm_offers(&sources.hub, vram, search).await,
    }
}

/// Strata's models, with whether `total` GB of memory, card and RAM
/// together, holds each.
fn strata_offers(total: f64) -> Vec<Offer> {
    let qwen = STRATA_QWEN.iter().map(|(id, what, need)| Offer {
        id: (*id).to_owned(),
        title: format!("Qwen3.8-Flash-Next {}", id.to_uppercase()),
        about: format!("{what} · needs {need:.0} GB of memory"),
        fits: *need <= total,
        family: "qwen".to_owned(),
        ..Offer::default()
    });
    let deepseek = STRATA_DEEPSEEK
        .iter()
        .map(|(id, name, what, need, disk)| Offer {
            id: (*id).to_owned(),
            title: format!("DeepSeek-V4.1-Flash {name}"),
            about: format!("{what} · needs {need:.0} GB of memory and {disk:.0} GB of disk"),
            fits: *need <= total,
            family: STRATA_DEEPSEEK_FAMILY.to_owned(),
            ..Offer::default()
        });
    qwen.chain(deepseek).filter(|offer| offer.fits).collect()
}

/// Whether the offer `offer` of Strata's is one of its `DeepSeek` sets,
/// which take a context of their own.
pub(super) fn strata_deepseek(family: &str) -> bool {
    family == STRATA_DEEPSEEK_FAMILY
}

/// The files `test` picks from the repository `repo` on the Hugging Face
/// at `hub`, each with its size and its SHA-256 where one is published.
async fn hub_files(
    hub: &str,
    repo: &str,
    test: impl Fn(&str) -> bool,
) -> Result<Vec<(String, u64, Option<String>)>, String> {
    let tree = hub_json(&format!("{hub}/api/models/{repo}/tree/main?recursive=true")).await?;
    Ok(tree
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["type"] == "file")
        .filter_map(|f| {
            let path = f["path"].as_str().filter(|p| test(p))?;
            let size = f["lfs"]["size"]
                .as_u64()
                .or(f["size"].as_u64())
                .unwrap_or(0);
            Some((
                path.to_owned(),
                size,
                f["lfs"]["oid"].as_str().map(str::to_owned),
            ))
        })
        .collect())
}

/// The format of a Basalt pack, from its first bytes: `BASALTMF`, then the
/// version, little-endian.
fn basalt_format_in(head: &[u8]) -> Option<u32> {
    let version = head.strip_prefix(b"BASALTMF")?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*version))
}

/// The format of the pack at `path`.
pub(super) fn basalt_format(path: &Path) -> Option<u32> {
    use std::io::Read as _;
    let mut head = [0_u8; 12];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    basalt_format_in(&head)
}

/// The format of the pack `file` of `repo` on Hugging Face, from its first
/// bytes alone.
async fn basalt_format_online(hub: &str, repo: &str, file: &str) -> Option<u32> {
    let head = reqwest::Client::new()
        .get(format!("{hub}/{repo}/resolve/main/{file}"))
        .header("User-Agent", "harlo")
        .header("Range", "bytes=0-11")
        .send()
        .await
        .ok()?
        .bytes()
        .await
        .ok()?;
    basalt_format_in(head.get(..12)?)
}

/// What a pack's file says of its size: `Qwen3.8-FN-GSQ-RCO-IQ3_S.basalt`
/// is `GSQ-RCO-IQ3_S`.
fn pack_size(file: &str) -> &str {
    let stem = name_of(file).trim_end_matches(".basalt");
    stem.split_once("-FN-")
        .map_or(stem, |(_, size)| size)
        .trim_end_matches("_v2")
}

/// Basalt's packs, the smallest first, with whether `total` GB of memory
/// holds each.
///
/// A build reads one format of pack and the repository can hold several,
/// which the names don't tell: only the newest format's are offered, the
/// one the latest release reads.
async fn basalt_offers(hub: &str, total: f64) -> Result<Vec<Offer>, String> {
    let mut packs = hub_files(hub, BASALT_REPO, |p| p.ends_with(".basalt")).await?;
    packs.sort_by_key(|(_, size, _)| *size);
    let formats = futures_util::future::join_all(
        packs
            .iter()
            .map(|(file, _, _)| basalt_format_online(hub, BASALT_REPO, file)),
    )
    .await;
    let newest = formats.iter().flatten().max().copied();
    Ok(packs
        .into_iter()
        .zip(formats)
        .filter(|(_, format)| format.is_none() || *format == newest)
        .map(|((file, size, _), _)| {
            let fits = gigabytes(size) <= total * SPLIT_SHARE;
            Offer {
                id: file.clone(),
                title: format!("Qwen3.8-Flash-Next {}", pack_size(&file)),
                about: format!(
                    "{:.0} GB to download · {}",
                    gigabytes(size),
                    if fits {
                        "runs on the card and RAM together"
                    } else {
                        "too big for this computer"
                    }
                ),
                fits,
                repo: BASALT_REPO.to_owned(),
                file,
                bytes: size,
                ..Offer::default()
            }
        })
        .collect())
}

/// What a `NInfer` model is called: `neroued/Qwen3.8-27B-nvfp4-NInfer` is
/// `Qwen3.8-27B-NVFP4`.
fn ninfer_name(repo: &str) -> String {
    name_of(repo)
        .trim_end_matches("-NInfer")
        .replace("nvfp4", "NVFP4")
}

/// Whether `path` is one of a `NInfer` model's files: its entry file or
/// one of the parts kept beside it.
fn ninfer_file(path: &str) -> bool {
    path.ends_with(".ninfer") || path.contains(".ninfer.part-")
}

/// The folder of a `NInfer` build's source with a card for each model it
/// serves, named as the model's repository.
const NINFER_CARDS: &str = "model-cards";

/// Marks the `NInfer` models in `offers` that the build with `program`
/// doesn't serve, and puts them last.
///
/// A model can be published before the engine serves it. The build's
/// source has a card for each model it serves; a build whose source has
/// none is taken to serve them all.
pub fn ninfer_build_serves(offers: &mut [Offer], program: &Path) {
    let Some(cards) = program
        .ancestors()
        .skip(1)
        .take(6)
        .map(|folder| folder.join(NINFER_CARDS))
        .find(|folder| folder.is_dir())
    else {
        return;
    };
    for offer in offers.iter_mut() {
        let name = offer.repo.rsplit('/').next().unwrap_or_default();
        if !cards.join(name).is_dir() {
            let size = offer.about.split(" · ").next().unwrap_or_default();
            offer.about = format!("{size} · not served by the NInfer build installed");
            offer.fits = false;
        }
    }
    offers.sort_by_key(|offer| !offer.fits);
}

/// `NInfer`'s official models for one card, the most downloaded first,
/// with how each fits a card of `vram` GB and `total` GB with the RAM.
async fn ninfer_offers(hub: &str, vram: f64, total: f64) -> Result<Vec<Offer>, String> {
    let list = hub_json(&format!(
        "{hub}/api/models?author={NINFER_AUTHOR}&search=NInfer&sort=downloads&direction=-1&limit=30"
    ))
    .await?;
    // One of them needs two computers linked together.
    let repos: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .filter(|repo| repo.ends_with("-NInfer") && !repo.contains("GLM"))
        .collect();
    let sizes = futures_util::future::join_all(repos.iter().map(|repo| async move {
        hub_files(hub, repo, ninfer_file).await.map_or(0, |files| {
            files.iter().map(|(_, size, _)| size).sum::<u64>()
        })
    }))
    .await;
    Ok(repos
        .into_iter()
        .zip(sizes)
        .map(|(repo, bytes)| {
            let size = gigabytes(bytes);
            let how = if bytes == 0 {
                "size unknown"
            } else if size <= vram * VLLM_SHARE {
                "fits on the card"
            } else if size <= total * SPLIT_SHARE {
                "its experts stay in RAM"
            } else {
                "too big for this computer"
            };
            Offer {
                id: repo.clone(),
                title: ninfer_name(&repo),
                about: format!("{size:.0} GB to download · {how}"),
                fits: bytes == 0 || size <= total * SPLIT_SHARE,
                repo,
                bytes,
                ..Offer::default()
            }
        })
        .collect())
}

/// Models for MLX, and for vLLM on a Mac: repositories in MLX's format that anyone may
/// download. The most downloaded of the MLX community's that fit in `ram`
/// GB of memory, or those matching `search`, fitting or not.
///
/// Their sizes are their files': Hugging Face counts a packed model's
/// parameters unpacked, several times what it takes.
async fn mlx_offers(hub: &str, ram: f64, search: &str) -> Result<Vec<Offer>, String> {
    let base = format!(
        "{hub}/api/models?pipeline_tag=text-generation&library=mlx&sort=downloads\
         &direction=-1&expand[]=downloads&expand[]=gated&expand[]=config"
    );
    let search = search.trim();
    let url = if search.is_empty() {
        format!("{base}&limit={VLLM_MAC_LOOKED_AT}&author={VLLM_MAC_AUTHOR}")
    } else {
        let query = search
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("%20")
            .replace('&', "%26")
            .replace('#', "%23");
        format!("{base}&limit={VLLM_MAC_LOOKED_AT}&search={query}")
    };
    let list = hub_json(&url).await?;
    let candidates: Vec<(String, String)> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let family = model["config"]["model_type"].as_str().unwrap_or_default();
            let repo = model["id"].as_str()?;
            // Gated ones need an account; one of no known family, or made
            // to embed or rank text, isn't a chat model.
            let lower = repo.to_lowercase();
            let chat = !family.is_empty() && !lower.contains("embed") && !lower.contains("rerank");
            (model["gated"].as_bool() == Some(false) && chat)
                .then(|| (repo.to_owned(), family.to_owned()))
        })
        .collect();
    let sized = futures_util::stream::iter(candidates)
        .map(|(repo, family)| async move {
            let bytes: u64 = hub_files(hub, &repo, vllm_file)
                .await
                .map_or(0, |files| files.iter().map(|(_, size, _)| size).sum());
            (repo, family, bytes)
        })
        .buffered(VLLM_MAC_ASKED_AT_ONCE)
        .collect::<Vec<_>>()
        .await;
    Ok(sized
        .into_iter()
        .filter(|(_, _, bytes)| *bytes > 0)
        .map(|(repo, family, bytes)| {
            let fits = gigabytes(bytes) <= ram * VLLM_MAC_SHARE;
            Offer {
                id: repo.clone(),
                title: name_of(&repo).to_owned(),
                about: format!(
                    "{} · {:.1} GB · {}",
                    repo.split('/').next().unwrap_or_default(),
                    gigabytes(bytes),
                    if fits {
                        "fits in memory"
                    } else {
                        "too big for this Mac's memory"
                    }
                ),
                fits,
                repo,
                bytes,
                family,
                ..Offer::default()
            }
        })
        .filter(|offer| offer.fits || !search.is_empty())
        .take(VLLM_OFFERED)
        .collect())
}

/// The bytes a repository's weights take, from Hugging Face's count of its
/// parameters by type.
fn weights_bytes(model: &Value) -> u64 {
    // gpt-oss packs two of its 4-bit values into each byte it counts.
    let mxfp4 = model["config"]["quantization_config"]["quant_method"] == "mxfp4";
    model["safetensors"]["parameters"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(kind, count)| {
            let count = count.as_u64().unwrap_or(0);
            match kind.as_str() {
                "F64" | "I64" | "U64" => count * 8,
                "F32" | "I32" | "U32" => count * 4,
                "U8" if mxfp4 => count / 2,
                "I8" | "U8" | "BOOL" => count,
                kind if kind.starts_with("F8") => count,
                _ => count * 2,
            }
        })
        .sum()
}

/// Models for vLLM: repositories in Hugging Face's own format, full or
/// quantized, that anyone may download. The most downloaded of the
/// families it serves well that fit a card of `vram` GB, or those matching
/// `search`, fitting or not.
async fn vllm_offers(hub: &str, vram: f64, search: &str) -> Result<Vec<Offer>, String> {
    let base = format!(
        "{hub}/api/models?pipeline_tag=text-generation&library=safetensors&sort=downloads\
         &direction=-1&expand[]=downloads&expand[]=safetensors&expand[]=gated&expand[]=config"
    );
    let search = search.trim();
    let urls: Vec<String> = if search.is_empty() {
        VLLM_AUTHORS
            .iter()
            .map(|author| format!("{base}&limit=15&author={author}"))
            .collect()
    } else {
        let query = search
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("%20")
            .replace('&', "%26")
            .replace('#', "%23");
        vec![format!("{base}&limit=40&search={query}")]
    };
    let mut found: Vec<(u64, Offer)> = Vec::new();
    for url in urls {
        let list = hub_json(&url).await?;
        for model in list.as_array().into_iter().flatten() {
            let family = model["config"]["model_type"].as_str().unwrap_or_default();
            let Some(repo) = model["id"].as_str() else {
                continue;
            };
            // Gated ones need an account, and one of no known family may
            // not be a chat model at all.
            if model["gated"].as_bool() != Some(false) || family.is_empty() {
                continue;
            }
            let bytes = weights_bytes(model);
            if bytes == 0 {
                continue;
            }
            let fits = gigabytes(bytes) <= vram * VLLM_SHARE;
            found.push((
                model["downloads"].as_u64().unwrap_or(0),
                Offer {
                    id: repo.to_owned(),
                    title: name_of(repo).to_owned(),
                    about: format!(
                        "{} · {:.1} GB · {}",
                        repo.split('/').next().unwrap_or_default(),
                        gigabytes(bytes),
                        if fits {
                            "fits on the card"
                        } else {
                            "too big for this card"
                        }
                    ),
                    fits,
                    repo: repo.to_owned(),
                    bytes,
                    family: family.to_owned(),
                    ..Offer::default()
                },
            ));
        }
    }
    found.sort_by_key(|(downloads, _)| std::cmp::Reverse(*downloads));
    Ok(found
        .into_iter()
        .map(|(_, offer)| offer)
        .filter(|offer| offer.fits || !search.is_empty())
        .take(VLLM_OFFERED)
        .collect())
}

/// Whether `path` is a file vLLM needs from a repository: its weights,
/// config and tokenizer, not other formats or extras.
fn vllm_file(path: &str) -> bool {
    let name = name_of(path);
    let other = ["original/", "metal/", "onnx/", "gguf/", "openvino/"]
        .iter()
        .any(|folder| path.starts_with(folder));
    let known = ["tokenizer.model", "merges.txt", "vocab.txt"].contains(&name);
    let ends = |end: &str| {
        Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(end))
    };
    !other
        && (known
            || ["safetensors", "json", "jinja", "tiktoken"]
                .iter()
                .any(|e| ends(e)))
}

/// vLLM's parsers for a model of `family` in the repository `repo`.
///
/// The family is its `config.json`'s `model_type`. The first parser reads
/// its tool calls, which agents need; the second its thinking, when vLLM
/// doesn't read that by itself.
#[must_use]
pub fn vllm_parsers(family: &str, repo: &str) -> (&'static str, Option<&'static str>) {
    let name = repo.to_lowercase();
    match family {
        "qwen3" | "qwen3_moe" | "qwen3_next" if name.contains("coder") => ("qwen3_coder", None),
        "qwen3" | "qwen3_moe" | "qwen3_next" => ("hermes", Some("qwen3")),
        "gpt_oss" => ("openai", Some("openai_gptoss")),
        "llama" => ("llama3_json", None),
        "llama4" => ("llama4_pythonic", None),
        "mistral" | "mistral3" | "ministral" => ("mistral", None),
        "glm4_moe" if name.contains("4.7") => ("glm47", Some("glm47")),
        "glm4_moe" => ("glm45", Some("glm45")),
        "deepseek_v3" if name.contains("r1") => ("deepseek_v3", Some("deepseek_r1")),
        "deepseek_v3" => ("deepseek_v31", None),
        "granite" | "granitemoe" | "granitemoehybrid" => ("granite4", None),
        // Most others, Qwen2 among them, write tool calls this way.
        _ => ("hermes", None),
    }
}

/// Downloads `fetches` one after another, skipping the files already
/// there, telling how far all of them together got. Dropping the stream
/// stops it.
pub fn fetch_all(fetches: Vec<Fetch>) -> impl Stream<Item = Download> + Send + 'static {
    let (sender, receiver) = tokio::sync::mpsc::channel(16);
    let work = async move {
        let total: u64 = fetches.iter().map(|f| f.size).sum::<u64>().max(1);
        let mut before = 0_u64;
        for fetch in fetches {
            let size = fetch.size;
            if !fetch.path.is_file() {
                let mut steps = Box::pin(fetch.download());
                while let Some(step) = steps.next().await {
                    let step = match step {
                        Download::Progress(fraction) => {
                            #[expect(
                                clippy::cast_precision_loss,
                                reason = "a fraction for a progress bar"
                            )]
                            let overall = (before as f64 + fraction * size as f64) / total as f64;
                            Download::Progress(overall.min(1.0))
                        }
                        Download::Done(Ok(())) => break,
                        failed @ Download::Done(Err(_)) => {
                            let _ = sender.send(failed).await;
                            return;
                        }
                    };
                    if sender.send(step).await.is_err() {
                        // Nobody's listening: stopped.
                        return;
                    }
                }
            }
            before += size;
        }
        let _ = sender.send(Download::Done(Ok(()))).await;
    };
    // The work runs on its own task from the first poll.
    let start = Some((Some(work), receiver));
    futures_util::stream::unfold(start, |state| async move {
        let (work, mut receiver) = state?;
        if let Some(work) = work {
            tokio::spawn(work);
        }
        let step = receiver.recv().await?;
        let over = matches!(step, Download::Done(_));
        Some((step, (!over).then_some((None, receiver))))
    })
}

/// The models the Ollama server at `base` has.
///
/// # Errors
///
/// When the server can't be reached.
pub async fn ollama_models(base: &str) -> Result<Vec<String>, String> {
    let answer: Value = reqwest::get(format!("{base}/api/tags"))
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Ollama isn't answering: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Ollama's answer didn't read: {e}"))?;
    Ok(answer["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_owned))
        .collect())
}

/// Has the Ollama server at `base` pull `model`, telling how far it got.
/// Dropping the stream stops it.
pub fn ollama_pull(base: &str, model: &str) -> impl Stream<Item = Download> + Send + 'static {
    let request = reqwest::Client::new()
        .post(format!("{base}/api/pull"))
        .json(&json!({ "model": model, "stream": true }));
    let start = futures_util::stream::once(async move {
        request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("Ollama couldn't pull it: {e}"))
    });
    start.flat_map(|sent| match sent {
        Err(why) => futures_util::stream::iter(vec![Download::Done(Err(why))]).boxed(),
        Ok(response) => pull_lines(response).boxed(),
    })
}

/// Ollama's pull progress, a JSON object a line, as download steps.
fn pull_lines(response: reqwest::Response) -> impl Stream<Item = Download> + Send {
    let state = Some((response, Vec::<u8>::new()));
    futures_util::stream::unfold(state, |state| async move {
        let (mut response, mut pending) = state?;
        loop {
            if let Some(end) = pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                let Ok(step) = serde_json::from_slice::<Value>(&line) else {
                    continue;
                };
                if let Some(error) = step["error"].as_str() {
                    return Some((Download::Done(Err(error.to_owned())), None));
                }
                if step["status"] == "success" {
                    return Some((Download::Done(Ok(())), None));
                }
                if let (Some(done), Some(total)) =
                    (step["completed"].as_u64(), step["total"].as_u64())
                {
                    #[expect(clippy::cast_precision_loss, reason = "a fraction for a progress bar")]
                    let fraction = done as f64 / total.max(1) as f64;
                    return Some((Download::Progress(fraction), Some((response, pending))));
                }
                continue;
            }
            match response.chunk().await {
                Ok(Some(piece)) => pending.extend_from_slice(&piece),
                Ok(None) => {
                    return Some((
                        Download::Done(
                            Err("Ollama stopped before the model was whole.".to_owned()),
                        ),
                        None,
                    ));
                }
                Err(e) => {
                    return Some((
                        Download::Done(Err(format!("The pull broke off: {e}"))),
                        None,
                    ));
                }
            }
        }
    })
}

/// llama.cpp's model files, kept in a folder and downloaded from Hugging
/// Face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    /// Where they're kept.
    folder: PathBuf,
    /// Hugging Face's address.
    hub: String,
}

impl ModelFiles {
    /// The user's, in `$XDG_DATA_HOME/harlo/models`. `None` when the system
    /// has no data folder.
    #[must_use]
    pub fn user() -> Option<Self> {
        Some(Self::new(
            crate::paths::data()?.join("models"),
            &Sources::from_env().hub,
        ))
    }

    /// Files in `folder`, from the Hugging Face at `hub`.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>, hub: &str) -> Self {
        Self {
            folder: folder.into(),
            hub: hub.trim_end_matches('/').to_owned(),
        }
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Where `suggestion`'s file is kept once downloaded; `None` until it
    /// is.
    #[must_use]
    pub fn downloaded(&self, suggestion: &Suggestion) -> Option<PathBuf> {
        // Also where an earlier Harlo kept them.
        [
            self.folder_of(&suggestion.repo, "--"),
            self.repo_folder(&suggestion.repo),
        ]
        .into_iter()
        .find_map(|folder| {
            std::fs::read_dir(folder)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| at_quant(&p.to_string_lossy(), &suggestion.quant))
        })
    }

    /// The folder `repo`'s files are kept in, its slash written as `join`.
    fn folder_of(&self, repo: &str, join: &str) -> PathBuf {
        self.folder.join(repo.replace('/', join))
    }

    /// The folder a whole repository's files are kept in.
    #[must_use]
    pub fn repo_folder(&self, repo: &str) -> PathBuf {
        self.folder_of(repo, "__")
    }

    /// Finds `suggestion`'s file at its quantization in its repository.
    ///
    /// # Errors
    ///
    /// When Hugging Face can't be reached or the repository has no single
    /// file at that quantization.
    pub async fn find(&self, suggestion: &Suggestion) -> Result<Fetch, String> {
        let url = format!("{}/api/models/{}/tree/main", self.hub, suggestion.repo);
        let files: Value = reqwest::get(&url)
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("Couldn't list {}'s files: {e}", suggestion.title))?
            .json()
            .await
            .map_err(|e| format!("Hugging Face's answer didn't read: {e}"))?;
        let file = files
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| f["type"] == "file")
            .find(|f| {
                let path = f["path"].as_str().unwrap_or_default();
                // One file: a model split in parts isn't offered.
                at_quant(path, &suggestion.quant)
            })
            .ok_or_else(|| {
                format!(
                    "{} has no single {} file.",
                    suggestion.repo, suggestion.quant
                )
            })?;
        let path = file["path"].as_str().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or(path);
        Ok(Fetch {
            url: format!("{}/{}/resolve/main/{path}", self.hub, suggestion.repo),
            path: self
                .folder
                .join(suggestion.repo.replace('/', "--"))
                .join(name),
            size: file["size"].as_u64().unwrap_or(0),
            sha256: file["lfs"]["oid"].as_str().map(str::to_owned),
        })
    }
}

impl ModelFiles {
    /// Whether `offer`'s files for `engine` are here, all of them.
    ///
    /// Ollama keeps its own models and Strata downloads its own, so theirs
    /// never count as here.
    #[must_use]
    pub fn have(&self, engine: Engine, offer: &Offer) -> bool {
        let folder = self.repo_folder(&offer.repo);
        let entries = || {
            std::fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
        };
        // A folder an earlier Harlo filled has no mark: it counts when its
        // files are there and none is half downloaded.
        let whole =
            |needed: &str| entries().any(|n| n.ends_with(needed)) && !entries().any(|n| part(&n));
        match engine {
            Engine::Ollama | Engine::Strata => false,
            Engine::LlamaCpp => self.downloaded(&offer.suggestion()).is_some(),
            Engine::Basalt => folder.join(&offer.file).is_file(),
            Engine::Ninfer => folder.join(COMPLETE).is_file() || whole(".ninfer"),
            Engine::Vllm | Engine::Mlx => {
                folder.join(COMPLETE).is_file()
                    || (folder.join("config.json").is_file() && whole(".safetensors"))
            }
        }
    }

    /// What `engine`'s server is given to serve `offer`: llama.cpp's file,
    /// a pack, `NInfer`'s entry file, or the folder of a repository.
    #[must_use]
    pub fn path(&self, engine: Engine, offer: &Offer) -> Option<PathBuf> {
        let folder = self.repo_folder(&offer.repo);
        match engine {
            Engine::Ollama | Engine::Strata => None,
            Engine::LlamaCpp => self.downloaded(&offer.suggestion()),
            Engine::Basalt => Some(folder.join(&offer.file)),
            Engine::Vllm | Engine::Mlx => Some(folder),
            Engine::Ninfer => std::fs::read_dir(&folder)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .find(|p| p.extension().is_some_and(|e| e == "ninfer")),
        }
    }

    /// The files to download for `engine` to serve `offer`.
    ///
    /// # Errors
    ///
    /// When Hugging Face can't be reached, or the repository lacks what
    /// the engine needs.
    pub async fn fetches(&self, engine: Engine, offer: &Offer) -> Result<Vec<Fetch>, String> {
        let repo = offer.repo.as_str();
        let files = match engine {
            Engine::Ollama | Engine::Strata => return Ok(Vec::new()),
            Engine::LlamaCpp => return Ok(vec![self.find(&offer.suggestion()).await?]),
            Engine::Basalt => hub_files(&self.hub, repo, |p| p == offer.file).await?,
            Engine::Ninfer => {
                let mut files = hub_files(&self.hub, repo, ninfer_file).await?;
                files.sort_by_key(|(path, _, _)| !path.ends_with(".ninfer"));
                if !files
                    .first()
                    .is_some_and(|(p, _, _)| p.ends_with(".ninfer"))
                {
                    return Err(format!("{repo} has no .ninfer file."));
                }
                files
            }
            Engine::Vllm | Engine::Mlx => {
                let files = hub_files(&self.hub, repo, vllm_file).await?;
                if !files.iter().any(|(p, _, _)| p.ends_with(".safetensors")) {
                    return Err(format!(
                        "{repo} has no safetensors weights for {}.",
                        engine.name()
                    ));
                }
                files
            }
        };
        if files.is_empty() {
            return Err(format!("{repo} doesn't have {} any more.", offer.title));
        }
        let folder = self.repo_folder(repo);
        Ok(files
            .into_iter()
            .map(|(path, size, sha256)| Fetch {
                url: format!("{}/{repo}/resolve/main/{path}", self.hub),
                path: folder.join(&path),
                size,
                sha256,
            })
            .collect())
    }

    /// Marks `offer`'s folder as holding all its files.
    pub fn mark_whole(&self, offer: &Offer) {
        if !offer.repo.is_empty() {
            let _ = std::fs::write(self.repo_folder(&offer.repo).join(COMPLETE), "");
        }
    }
}

/// Whether the file called `name` is a download that isn't whole yet.
fn part(name: &str) -> bool {
    Path::new(&name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("part"))
}

/// Whether `path` is a GGUF file at `quant`: its name ends with it, as
/// `Model-Q6_K.gguf` does (and `Model-UD-Q6_K_XL.gguf` doesn't).
fn at_quant(path: &str, quant: &str) -> bool {
    let path = Path::new(path);
    let gguf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
    let stem = path.file_stem().map(|s| s.to_string_lossy());
    gguf && stem.is_some_and(|stem| {
        stem.rsplit(['-', '.'])
            .next()
            .is_some_and(|last| last.eq_ignore_ascii_case(quant))
    })
}
