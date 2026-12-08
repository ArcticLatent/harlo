//! Models on the computer the server runs on: its hardware, the engines
//! that serve models, the models that fit, and their downloads.
//!
//! | engine | installed from | serves |
//! |---|---|---|
//! | Ollama | its GitHub release | every model it pulled |
//! | llama.cpp | its GitHub build for the graphics card | one GGUF file |
//! | vLLM | `PyPI`, by `uv` from its GitHub release, into a Python of its own | one Hugging Face repository |
//! | Strata | its own installer from its GitHub release | one of its tuned models |
//! | Basalt | its release's source, built there | one of its packs |
//! | `NInfer` | its latest source, built there | one of its models |
//!
//! Engines go into `<data>/harlo/engines/<engine>`, checked against the
//! published SHA-256 where one is published, and models into
//! `<data>/harlo/models`. Strata's installer keeps to its own
//! `~/.local/share/strata` and `~/.local/bin/strata`. Nothing runs as root.
//!
//! All of this happens where it's called: Harlo's server calls it, so a
//! window following a server on another computer sets up that computer.

// Rust guideline compliant 2026-10-09

mod build;
mod engines;
mod models;
mod server;

pub use engines::{Asset, Engines, Install, Installed, Platform, Release, Sources, newer};
pub use models::{
    Fit, ModelFiles, Offer, STRATA_QWEN, Suggestion, fetch_all, ninfer_build_serves, offers,
    ollama_models, ollama_pull, suggest, vllm_parsers,
};
pub use server::{
    Launch, Served, Serving, Status, Steady, answers, base_url, free_port, log_status, log_tail,
    served, stop_group,
};

use llmfit_core::hardware::{GpuBackend, SystemSpecs};

/// A program that serves models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    /// Ollama: pulls models by name and serves all of them.
    Ollama,
    /// llama.cpp's `llama-server`: serves one GGUF file.
    LlamaCpp,
    /// vLLM: serves a Hugging Face repository, whole on an NVIDIA card.
    Vllm,
    /// Strata: its own tuned models, split between the card and memory.
    Strata,
    /// Basalt: its packs of one model, on an NVIDIA Blackwell card.
    Basalt,
    /// `NInfer`: its own models, on an RTX 5090.
    Ninfer,
    /// MLX's own server: serves a repository in MLX's format, on a Mac
    /// with an Apple processor.
    Mlx,
}

/// Whether an engine suits a computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suit {
    /// It does.
    Yes,
    /// It runs, with a caveat worth saying.
    Careful(String),
    /// It doesn't, and why.
    No(String),
}

impl Suit {
    /// Whether the engine runs at all.
    #[must_use]
    pub fn runs(&self) -> bool {
        !matches!(self, Self::No(_))
    }

    /// The caveat or the reason, empty when there's none.
    #[must_use]
    pub fn why(&self) -> &str {
        match self {
            Self::Yes => "",
            Self::Careful(why) | Self::No(why) => why,
        }
    }
}

/// The memory Strata's smallest model needs, card and RAM together, in GB.
const STRATA_LEAST_GB: f64 = 38.0;

/// The memory Basalt's smallest pack needs, card and RAM together, in GB.
const BASALT_LEAST_GB: f64 = 78.0;

/// The graphics memory under which vLLM holds small models only, in GB.
const VLLM_SMALL_GB: f64 = 8.0;

/// The graphics memory Strata needs on an NVIDIA card, in GB.
const STRATA_CARD_GB: f64 = 12.0;

/// NVIDIA's compute capability from which vLLM runs (the RTX 20 series).
const VLLM_COMPUTE: f32 = 7.5;

impl Engine {
    /// All of them, in the order Settings shows them.
    pub const ALL: [Self; 7] = [
        Self::Ollama,
        Self::LlamaCpp,
        Self::Vllm,
        Self::Strata,
        Self::Basalt,
        Self::Ninfer,
        Self::Mlx,
    ];

    /// Its name for people.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LlamaCpp => "llama.cpp",
            Self::Vllm => "vLLM",
            Self::Strata => "Strata",
            Self::Basalt => "Basalt",
            Self::Ninfer => "NInfer",
            Self::Mlx => "MLX",
        }
    }

    /// Its name in folders, config and the server's API.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::LlamaCpp => "llamacpp",
            Self::Vllm => "vllm",
            Self::Strata => "strata",
            Self::Basalt => "basalt",
            Self::Ninfer => "ninfer",
            Self::Mlx => "mlx",
        }
    }

    /// The engine with the ID `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    /// What it's good at, in a sentence.
    #[must_use]
    pub fn about(self) -> &'static str {
        match self {
            Self::Ollama => "The easiest: it gets a model by name and does the rest.",
            Self::LlamaCpp => "Runs one model file, the quickest way on one computer.",
            Self::Vllm => {
                "The fastest when several sessions run at once: Hugging Face models in \
                 their own format, whole on an NVIDIA card or on a Mac's Apple processor."
            }
            Self::Strata => {
                "Qwen3.8-Flash-Next and DeepSeek-V4.1-Flash on consumer hardware, tuned \
                 for the card."
            }
            Self::Basalt => {
                "Qwen3.8-Flash-Next on an NVIDIA Blackwell card, its experts in memory \
                 where the card is full. Built on the computer."
            }
            Self::Ninfer => {
                "Made for the RTX 5090: Qwen3.6 and Qwen3.8 with fast drafts. Built on \
                 the computer."
            }
            Self::Mlx => {
                "Apple's own for its processors: Hugging Face models in MLX's format, \
                 the lightest way on a Mac."
            }
        }
    }

    /// The port its server listens on unless it's taken.
    #[must_use]
    pub fn port(self) -> u16 {
        match self {
            Self::Ollama => 11_434,
            Self::LlamaCpp => 8_080,
            Self::Vllm => 8_000,
            Self::Strata => 8_081,
            Self::Basalt => 8_082,
            Self::Ninfer => 8_083,
            Self::Mlx => 8_084,
        }
    }

    /// The program that serves.
    #[must_use]
    pub fn program(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::LlamaCpp => "llama-server",
            Self::Vllm => "vllm",
            Self::Strata => "strata",
            Self::Basalt => "basalt",
            Self::Ninfer => "ninfer-serve",
            Self::Mlx => "mlx_lm.server",
        }
    }

    /// The GitHub repository its install starts from; vLLM's and MLX's
    /// is `uv`'s, which then installs them: from `PyPI`, or vLLM on a Mac
    /// from the releases of vLLM and of its version for Apple's
    /// processors.
    #[must_use]
    pub fn repo(self) -> &'static str {
        match self {
            Self::Ollama => "ollama/ollama",
            Self::LlamaCpp => "ggml-org/llama.cpp",
            Self::Vllm | Self::Mlx => "astral-sh/uv",
            Self::Strata => "Niko1221/Strata",
            Self::Basalt => "jesdga95/basalt",
            Self::Ninfer => "Neroued/ninfer",
        }
    }

    /// Whether Harlo sets it up on a computer with this system: on a Mac
    /// (`mac`), Ollama, llama.cpp, vLLM and MLX, which is for a Mac alone.
    ///
    /// vLLM has a version for Apple's processors, which runs models in
    /// MLX's format. Basalt and `NInfer` are made for NVIDIA cards and
    /// have none for a Mac. Strata has one, with models and needs of its
    /// own that Harlo doesn't know yet. An engine that isn't set up on a
    /// system isn't listed there.
    #[must_use]
    pub fn listed(self, mac: bool) -> bool {
        match self {
            Self::Ollama | Self::LlamaCpp | Self::Vllm => true,
            Self::Mlx => mac,
            Self::Strata | Self::Basalt | Self::Ninfer => !mac,
        }
    }

    /// Whether one of its servers answers on a port by a path only it has,
    /// so a server started outside Harlo is known for what it is.
    #[must_use]
    pub fn known_by_port(self) -> bool {
        matches!(self, Self::Ollama | Self::LlamaCpp)
    }

    /// The contexts its server can be given, in tokens; 0 stands for as
    /// much as fits, and an empty list for an engine that picks by itself.
    #[must_use]
    pub fn contexts(self) -> &'static [u32] {
        match self {
            Self::Ollama => &[0, 16_384, 32_768, 65_536, 131_072],
            Self::LlamaCpp | Self::Vllm => &[0, 16_384, 32_768, 65_536, 131_072, 262_144],
            // Its server takes the model's own, whole.
            Self::Mlx => &[],
            Self::Strata | Self::Basalt => &[32_768, 65_536, 131_072, 262_144],
            // Its drafts take more of the card as the context grows.
            Self::Ninfer => &[32_768, 65_536, 131_072, 196_608],
        }
    }

    /// The context its server gets unless another is chosen.
    #[must_use]
    pub fn context(self) -> u32 {
        match self {
            Self::Ollama | Self::LlamaCpp | Self::Vllm | Self::Mlx => 0,
            Self::Strata | Self::Basalt | Self::Ninfer => 65_536,
        }
    }

    /// Whether `computer` can run it, and what to know when it can only
    /// just, or why it can't.
    #[must_use]
    pub fn suits(self, computer: &Computer) -> Suit {
        if !self.listed(computer.mac) {
            return Suit::No(if computer.mac {
                format!("Harlo doesn't set {} up on a Mac.", self.name())
            } else {
                format!("{} runs on a Mac with an Apple processor.", self.name())
            });
        }
        let total = computer.vram_gb.unwrap_or(0.0) + computer.ram_gb;
        let vram = computer.vram_gb.unwrap_or(0.0);
        match self {
            Self::Ollama | Self::LlamaCpp => match computer.maker {
                Maker::None => Suit::Careful(
                    "Runs on the processor here: fine for small models, slow for big ones."
                        .to_owned(),
                ),
                Maker::Intel if self == Self::Ollama => Suit::Careful(
                    "Ollama doesn't use Intel graphics: it runs on the processor.".to_owned(),
                ),
                _ => Suit::Yes,
            },
            Self::Strata => {
                let spark = computer.cards.iter().any(|c| c.name.contains("GB10"));
                if computer.arm && !spark {
                    return Suit::No(
                        "On an ARM computer, Strata runs on the NVIDIA DGX Spark only.".to_owned(),
                    );
                }
                match computer.maker {
                    Maker::None => Suit::No(
                        "Needs an NVIDIA RTX, a supported AMD Radeon or an Intel Arc card."
                            .to_owned(),
                    ),
                    Maker::Nvidia if vram < STRATA_CARD_GB => {
                        Suit::No("Needs an NVIDIA card with 12 GB or more.".to_owned())
                    }
                    _ if total < STRATA_LEAST_GB => Suit::Careful(format!(
                        "Its smallest model needs about 38 GB of memory, card and RAM \
                         together; this computer has {total:.0} GB."
                    )),
                    _ => Suit::Yes,
                }
            }
            // A Mac's vLLM runs on Apple's processors alone, as MLX does.
            Self::Mlx => {
                if computer.maker == Maker::Apple {
                    Suit::Yes
                } else {
                    Suit::No("Needs a Mac with an Apple processor.".to_owned())
                }
            }
            Self::Vllm if computer.mac => {
                if computer.maker == Maker::Apple {
                    Suit::Yes
                } else {
                    Suit::No("Needs a Mac with an Apple processor.".to_owned())
                }
            }
            Self::Vllm => match computer.maker {
                Maker::Nvidia if computer.cards.iter().all(|c| c.compute() < VLLM_COMPUTE) => {
                    Suit::No(
                        "Needs an NVIDIA card from the RTX 20 series (Turing) or newer.".to_owned(),
                    )
                }
                Maker::Nvidia if vram < VLLM_SMALL_GB => Suit::Careful(
                    "Small models only: vLLM keeps the whole model on the card, and this \
                     one has under 8 GB."
                        .to_owned(),
                ),
                Maker::Nvidia => Suit::Yes,
                _ => Suit::No("Needs an NVIDIA card.".to_owned()),
            },
            Self::Basalt => {
                // Blackwell cards have compute capability 12.
                if !computer.cards.iter().any(|c| c.compute.starts_with("12.")) {
                    return Suit::No("Needs an NVIDIA Blackwell card (RTX 50 series).".to_owned());
                }
                let missing = build::basalt_tools_missing();
                if !missing.is_empty() {
                    return Suit::No(needs_tools(&missing));
                }
                if total < BASALT_LEAST_GB {
                    return Suit::No(format!(
                        "Its smallest model needs about {BASALT_LEAST_GB:.0} GB of memory, card \
                         and RAM together; this computer has {total:.0} GB."
                    ));
                }
                Suit::Yes
            }
            Self::Ninfer => {
                if !computer.cards.iter().any(|c| c.name.contains("5090")) {
                    return Suit::No("Needs an NVIDIA RTX 5090.".to_owned());
                }
                let missing = build::ninfer_tools_missing();
                if !missing.is_empty() {
                    return Suit::No(needs_tools(&missing));
                }
                Suit::Yes
            }
        }
    }
}

/// Why an engine that is built where it's installed can't be: the tools
/// that are `missing`.
fn needs_tools(missing: &[String]) -> String {
    format!(
        "It's built on the computer, which needs {} installed first.",
        missing.join(", ")
    )
}

/// Who made the graphics card models run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maker {
    /// NVIDIA.
    Nvidia,
    /// AMD.
    Amd,
    /// Intel.
    Intel,
    /// Apple: the graphics of its own processors, which share the
    /// computer's memory.
    Apple,
    /// There's no card for models.
    None,
}

/// An NVIDIA graphics card.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// Its name, such as `NVIDIA GeForce RTX 5090`.
    pub name: String,
    /// Its memory, in GB.
    pub vram_gb: f64,
    /// Its compute capability, such as `12.0`.
    pub compute: String,
}

impl Card {
    /// Its compute capability as a number; 0 when the driver didn't say.
    #[must_use]
    pub fn compute(&self) -> f32 {
        self.compute.trim().parse().unwrap_or(0.0)
    }
}

/// What runs models on a computer.
#[derive(Debug, Clone)]
pub struct Computer {
    /// The graphics card models run on, if any.
    pub gpu: Option<String>,
    /// Its memory, in GB.
    pub vram_gb: Option<f64>,
    /// The computer's memory, in GB.
    pub ram_gb: f64,
    /// Which builds of the engines suit it.
    pub build: Build,
    /// Who made its graphics card.
    pub maker: Maker,
    /// Its NVIDIA cards, as the driver lists them.
    pub cards: Vec<Card>,
    /// Whether its processor is an ARM one.
    pub arm: bool,
    /// Whether it is a Mac.
    pub mac: bool,
    /// The space free where engines and models go, in GB, when known.
    pub disk_free_gb: Option<f64>,
    /// What llmfit measured, for fitting models.
    pub specs: SystemSpecs,
}

/// The kind of engine build a computer needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    /// NVIDIA's CUDA; `13` when the driver runs CUDA 13 (580 or newer).
    Cuda {
        /// Whether CUDA 13 builds run.
        cuda13: bool,
    },
    /// AMD's `ROCm`.
    Rocm,
    /// Vulkan, for other graphics cards.
    Vulkan,
    /// Apple's Metal, on a Mac with an Apple processor.
    Metal,
    /// The processor alone.
    Cpu,
}

impl Computer {
    /// Looks at this computer's graphics card, memory and disk; takes about
    /// a second, so call it off the UI's thread.
    #[must_use]
    pub fn detect() -> Self {
        let mut computer = Self::from_specs(SystemSpecs::detect(), nvidia_driver_major());
        computer.cards = nvidia_cards();
        if !computer.cards.is_empty() {
            computer.maker = Maker::Nvidia;
        }
        computer.disk_free_gb = crate::paths::data_home().and_then(|folder| disk_free_gb(&folder));
        computer
    }

    /// The computer llmfit measured as `specs`, with NVIDIA's driver at
    /// version `driver` (its major number).
    #[must_use]
    pub fn from_specs(specs: SystemSpecs, driver: Option<u32>) -> Self {
        let build = match specs.backend {
            GpuBackend::Cuda => Build::Cuda {
                cuda13: driver.is_some_and(|major| major >= 580),
            },
            GpuBackend::Rocm => Build::Rocm,
            GpuBackend::Vulkan | GpuBackend::Sycl => Build::Vulkan,
            GpuBackend::Metal => Build::Metal,
            GpuBackend::CpuArm | GpuBackend::CpuX86 | GpuBackend::Ascend => Build::Cpu,
        };
        let gpu = specs.gpu_name.clone().filter(|_| specs.has_gpu);
        let intel = gpu.as_deref().is_some_and(|name| name.contains("Intel"));
        let maker = match specs.backend {
            _ if gpu.is_none() => Maker::None,
            GpuBackend::Cuda => Maker::Nvidia,
            GpuBackend::Sycl => Maker::Intel,
            GpuBackend::Vulkan if intel => Maker::Intel,
            GpuBackend::Rocm | GpuBackend::Vulkan => Maker::Amd,
            GpuBackend::Metal => Maker::Apple,
            GpuBackend::CpuArm | GpuBackend::CpuX86 | GpuBackend::Ascend => Maker::None,
        };
        Self {
            gpu,
            vram_gb: specs.total_gpu_vram_gb.or(specs.gpu_vram_gb),
            ram_gb: specs.total_ram_gb,
            build,
            maker,
            cards: Vec::new(),
            arm: cfg!(target_arch = "aarch64"),
            mac: cfg!(target_os = "macos"),
            disk_free_gb: None,
            specs,
        }
    }

    /// A computer with the NVIDIA card `card`, `ram_gb` of memory and
    /// driver `driver`, whatever this one has: for trying what another
    /// computer would be offered.
    #[must_use]
    pub fn with_card(card: Option<Card>, ram_gb: f64, driver: u32) -> Self {
        let mut specs = SystemSpecs::detect().with_ram_override(ram_gb);
        if let Some(card) = &card {
            specs = specs.with_gpu_memory_override(card.vram_gb);
            specs.has_gpu = true;
            specs.gpu_name = Some(card.name.clone());
            specs.backend = GpuBackend::Cuda;
        } else {
            specs.has_gpu = false;
            specs.gpu_name = None;
            specs.gpu_vram_gb = None;
            specs.total_gpu_vram_gb = None;
            specs.gpu_available_gb = None;
            specs.gpus.clear();
            specs.backend = GpuBackend::CpuX86;
        }
        let mut computer = Self::from_specs(specs, Some(driver));
        computer.arm = false;
        computer.mac = false;
        computer.cards = card.into_iter().collect();
        computer
    }

    /// The graphics card and its memory, as Settings shows it.
    #[must_use]
    pub fn gpu_words(&self) -> String {
        match (&self.gpu, self.vram_gb) {
            // An Apple processor's graphics have no memory of their own.
            (Some(gpu), _) if self.maker == Maker::Apple => {
                format!("{gpu} · shares the computer's memory")
            }
            (Some(gpu), Some(vram)) => format!("{gpu} · {vram:.0} GB"),
            (Some(gpu), None) => gpu.clone(),
            (None, _) => "None for models: they run on the processor".to_owned(),
        }
    }
}

/// The major version of NVIDIA's driver, if it's loaded.
fn nvidia_driver_major() -> Option<u32> {
    let text = std::fs::read_to_string("/proc/driver/nvidia/version").ok()?;
    driver_major(&text)
}

/// The driver's major version in `/proc/driver/nvidia/version`'s `text`.
#[must_use]
pub fn driver_major(text: &str) -> Option<u32> {
    let line = text.lines().find(|l| l.contains("Kernel Module"))?;
    let after = line.split("Kernel Module").nth(1)?;
    let version = after.split_whitespace().find(|w| w.contains('.'))?;
    version.split('.').next()?.parse().ok()
}

/// The NVIDIA cards `nvidia-smi` lists; none without the driver.
fn nvidia_cards() -> Vec<Card> {
    let listed = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,compute_cap",
            "--format=csv,noheader,nounits",
        ])
        .stdin(std::process::Stdio::null())
        .output();
    match listed {
        Ok(out) if out.status.success() => cards_in(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// The cards in what `nvidia-smi` printed for name, memory in MiB and
/// compute capability, a card a line.
#[must_use]
pub fn cards_in(csv: &str) -> Vec<Card> {
    csv.lines()
        .filter_map(|line| {
            let mut fields = line.split(',').map(str::trim);
            let name = fields.next().filter(|n| !n.is_empty())?;
            let mib: f64 = fields.next()?.parse().ok()?;
            Some(Card {
                name: name.to_owned(),
                vram_gb: mib / 1024.0,
                compute: fields.next().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

/// The space free on the disk holding `folder`, in GB, as `df` tells it.
fn disk_free_gb(folder: &std::path::Path) -> Option<f64> {
    // The folder may not be there yet; its nearest parent is on the disk.
    let there = folder.ancestors().find(|p| p.exists())?;
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(there)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kilobytes: f64 = text
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(kilobytes / (1024.0 * 1024.0))
}
