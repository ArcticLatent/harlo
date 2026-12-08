//! Installing and updating the engines, into
//! `<data>/harlo/engines/<engine>`, and finding what's installed.
//!
//! Ollama and llama.cpp come as archives from their GitHub releases. vLLM
//! is installed from `PyPI` by `uv`, which comes from its own GitHub release.
//! Strata's release has an installer of its own. Basalt and `NInfer` have
//! no builds to download: their source is, and [`super::build`] builds it.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};

use futures_util::{Stream, StreamExt};
use serde_json::Value;

use super::build::{self, Teller};
use super::{Build, Engine};
use crate::download::{Download, Fetch};

/// The file naming the installed version, inside an engine's folder.
pub(super) const CURRENT: &str = "current";

/// The environment variable naming a stand-in for every site engines and
/// models come from, for tests: see [`Sources::at`].
const SOURCES_ENV: &str = "HARLO_MODEL_SOURCES";

/// The sites engines and models come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    /// GitHub's API, for releases and commits.
    pub github: String,
    /// GitHub's source archives.
    pub codeload: String,
    /// `PyPI`, for vLLM's version.
    pub pypi: String,
    /// Hugging Face, for models.
    pub hub: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            github: "https://api.github.com".to_owned(),
            codeload: "https://codeload.github.com".to_owned(),
            pypi: "https://pypi.org".to_owned(),
            hub: "https://huggingface.co".to_owned(),
        }
    }
}

impl Sources {
    /// A stand-in at `base` serving all of them, each under its name:
    /// `<base>/github`, `<base>/codeload`, `<base>/pypi` and `<base>/hub`.
    #[must_use]
    pub fn at(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            github: format!("{base}/github"),
            codeload: format!("{base}/codeload"),
            pypi: format!("{base}/pypi"),
            hub: format!("{base}/hub"),
        }
    }

    /// The real sites, or the stand-in `HARLO_MODEL_SOURCES` names.
    #[must_use]
    pub fn from_env() -> Self {
        std::env::var(SOURCES_ENV)
            .ok()
            .filter(|base| !base.trim().is_empty())
            .map_or_else(Self::default, |base| Self::at(&base))
    }
}

/// The system and processor a release's files are picked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Whether it's a Mac; otherwise Linux.
    pub mac: bool,
    /// Whether its processor is an ARM one; otherwise x86-64.
    pub arm: bool,
}

impl Platform {
    /// The one this program was built for.
    #[must_use]
    pub fn this() -> Self {
        Self {
            mac: cfg!(target_os = "macos"),
            arm: cfg!(target_arch = "aarch64"),
        }
    }
}

/// The repository of vLLM itself.
const VLLM_REPO: &str = "vllm-project/vllm";

/// The repository of the vLLM made for Apple's processors.
const VLLM_MAC_REPO: &str = "vllm-project/vllm-metal";

/// The file in which a release of it names the vLLM it's made for.
const VLLM_MAC_PIN: &str = ".github/vllm-release-tag.commit";

/// The Python its builds are picked for, as their names say it: the one
/// vLLM is installed into.
const VLLM_MAC_PYTHON_TAG: &str = "312";

/// The engines Harlo installed, and where their releases come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engines {
    /// Where engines are installed.
    folder: PathBuf,
    /// Where their releases come from.
    sources: Sources,
    /// Whether an engine on `PATH` counts as installed.
    system: bool,
    /// The home folder Strata's installer installs into.
    home: PathBuf,
    /// What their releases' files are picked for.
    platform: Platform,
}

/// An installed engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Its version, such as `0.40.17` or `b12648`.
    pub version: String,
    /// The program that serves.
    pub program: PathBuf,
    /// Whether Harlo installed it; otherwise it's the system's, on `PATH`.
    pub own: bool,
}

/// A release of an engine: its version and the files this computer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Its version.
    pub version: String,
    /// The archives to unpack, together.
    pub assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// Its name.
    pub name: String,
    /// Where it downloads from.
    pub url: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256, as GitHub publishes it.
    pub sha256: Option<String>,
}

/// A step of installing an engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Install {
    /// This much has downloaded, from 0 to 1.
    Downloading(f64),
    /// The archives are being unpacked.
    Unpacking,
    /// A later step, such as building it.
    Step {
        /// What is being done, such as `Building Basalt`.
        what: String,
        /// How far it is, from 0 to 1, when it tells.
        progress: Option<f64>,
        /// What it last said.
        detail: String,
    },
    /// It ended: the engine is installed, or why not.
    Done(Result<Installed, String>),
}

impl Engines {
    /// The user's engines, in `$XDG_DATA_HOME/harlo/engines`. `None` when
    /// the system has no data folder.
    #[must_use]
    pub fn user() -> Option<Self> {
        let data = crate::paths::data()?;
        let mut engines = Self::new(data.join("engines"), Sources::from_env());
        // Among stand-in sites, the system's own engines aren't part of
        // what is tried.
        engines.system = std::env::var_os(SOURCES_ENV).is_none();
        engines.home = dirs::home_dir()?;
        Some(engines)
    }

    /// Engines in `folder`, with releases from `sources`; only these
    /// count, not ones on `PATH`, and Strata's installer gets the folder
    /// `home` beside them as its home folder.
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>, sources: Sources) -> Self {
        let folder = folder.into();
        Self {
            home: folder.join("home"),
            folder,
            sources,
            system: false,
            platform: Platform::this(),
        }
    }

    /// MLX's newest release: `uv` for a Mac, and the version `PyPI` has
    /// of its package, which `uv` delivers.
    async fn mlx_for_a_mac(&self) -> Result<Release, String> {
        if !(self.platform.mac && self.platform.arm) {
            return Err("MLX needs a Mac with an Apple processor.".to_owned());
        }
        let uv = ask(&format!(
            "{}/repos/{}/releases/latest",
            self.sources.github,
            Engine::Mlx.repo()
        ))
        .await?;
        let name = "uv-aarch64-apple-darwin.tar.gz";
        let asset = assets(&uv)
            .into_iter()
            .find(|a| a.name == name && a.sha256.is_some())
            .ok_or_else(|| format!("uv's release has no {name} with a checksum."))?;
        let pypi = ask(&format!(
            "{}/pypi/{}/json",
            self.sources.pypi,
            build::MLX_PACKAGE
        ))
        .await?;
        let version = pypi["info"]["version"]
            .as_str()
            .ok_or("PyPI doesn't say MLX's version.")?;
        Ok(Release {
            version: version.to_owned(),
            assets: vec![asset],
        })
    }

    /// vLLM's newest release for a Mac: `uv`, the version of vLLM made for
    /// Apple's processors, and the vLLM that version names as its own.
    ///
    /// Its version is the Mac version's, which is what updates.
    async fn vllm_for_a_mac(&self) -> Result<Release, String> {
        if !self.platform.arm {
            return Err("vLLM on a Mac needs an Apple processor.".to_owned());
        }
        let github = &self.sources.github;
        let checked = |listed: Vec<Asset>, what: &str, test: &dyn Fn(&str) -> bool| {
            listed
                .into_iter()
                .find(|a| test(&a.name) && a.sha256.is_some())
                .ok_or_else(|| format!("{what} has no build for this Mac with a checksum."))
        };
        let uv = ask(&format!(
            "{github}/repos/{}/releases/latest",
            Engine::Vllm.repo()
        ))
        .await?;
        let uv = checked(assets(&uv), "uv's release", &|n| {
            n == "uv-aarch64-apple-darwin.tar.gz"
        })?;
        let metal = ask(&format!("{github}/repos/{VLLM_MAC_REPO}/releases/latest")).await?;
        let version = tag(&metal)?;
        let wheel = format!("-cp{VLLM_MAC_PYTHON_TAG}-cp{VLLM_MAC_PYTHON_TAG}-");
        let metal_wheel = checked(assets(&metal), "vLLM's Mac release", &|n| {
            n.starts_with("vllm_metal-") && n.contains(&wheel) && n.ends_with("_arm64.whl")
        })?;
        // The release says which vLLM it's made for, in a file of its own.
        let pin = ask(&format!(
            "{github}/repos/{VLLM_MAC_REPO}/contents/{VLLM_MAC_PIN}?ref=v{version}"
        ))
        .await?;
        let pinned =
            pinned_tag(&pin).ok_or("vLLM's Mac release doesn't say which vLLM it needs.")?;
        let core = ask(&format!(
            "{github}/repos/{VLLM_REPO}/releases/tags/{pinned}"
        ))
        .await?;
        let core_wheel = checked(assets(&core), &format!("vLLM {pinned}"), &|n| {
            n.starts_with("vllm-") && n.contains("+cpu-") && n.ends_with("_arm64.whl")
        })?;
        Ok(Release {
            version,
            assets: vec![uv, core_wheel, metal_wheel],
        })
    }

    /// The same, with releases picked for `platform` in place of this
    /// computer's: for trying what another computer would get.
    #[must_use]
    pub fn on(mut self, platform: Platform) -> Self {
        self.platform = platform;
        self
    }

    /// Where their releases and models come from.
    #[must_use]
    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// `engine`'s folder.
    #[must_use]
    pub fn home(&self, engine: Engine) -> PathBuf {
        self.folder.join(engine.id())
    }

    /// Where Strata's installer puts its program.
    fn strata_program(&self) -> PathBuf {
        self.home.join(".local").join("bin").join("strata")
    }

    /// The engine Harlo installed, or else the system's on `PATH` (for the
    /// user's engines).
    #[must_use]
    pub fn installed(&self, engine: Engine) -> Option<Installed> {
        self.own(engine).or_else(|| {
            if !self.system {
                return None;
            }
            let program = which::which(engine.program()).ok().or_else(|| {
                // Strata's own installer may have put it there before.
                let strata = self.strata_program();
                (engine == Engine::Strata && strata.is_file()).then_some(strata)
            })?;
            Some(Installed {
                version: String::new(),
                program,
                own: false,
            })
        })
    }

    /// The engine Harlo installed.
    #[must_use]
    pub fn own(&self, engine: Engine) -> Option<Installed> {
        let home = self.home(engine);
        let (version, program) = match engine {
            Engine::Vllm => {
                let program = home.join("env").join("bin").join("vllm");
                (vllm_version(&program).unwrap_or_default(), program)
            }
            Engine::Mlx => {
                let program = home.join("env").join("bin").join(engine.program());
                let version = package_version(&program, "mlx_lm").unwrap_or_default();
                (version, program)
            }
            Engine::Strata => (current(&home)?, self.strata_program()),
            Engine::Ollama | Engine::LlamaCpp | Engine::Basalt | Engine::Ninfer => {
                let version = current(&home)?;
                let folder = home.join(&version);
                let program = match engine {
                    Engine::Basalt => below(&folder, Path::new("bin/basalt")),
                    Engine::Ninfer => below(
                        &folder,
                        Path::new("build/rtx5090-release/apps/ninfer-serve"),
                    ),
                    _ => find_program(&folder, engine.program(), 4),
                }?;
                (version, program)
            }
        };
        program.is_file().then(|| Installed {
            version: version.trim_start_matches('v').to_owned(),
            program,
            own: true,
        })
    }

    /// The newest release of `engine`, with the files a computer needing
    /// `build` uses.
    ///
    /// # Errors
    ///
    /// When its site can't be reached or has no build for this computer.
    pub async fn latest(&self, engine: Engine, build: Build) -> Result<Release, String> {
        let github = &self.sources.github;
        let repo = engine.repo();
        let platform = self.platform;
        let arm = platform.arm;
        match engine {
            Engine::Ollama => {
                let release = ask(&format!("{github}/repos/{repo}/releases/latest")).await?;
                choose(engine, &release, build, platform)
            }
            Engine::LlamaCpp => {
                // Its builds are prereleases, newest first.
                let list = ask(&format!("{github}/repos/{repo}/releases?per_page=5")).await?;
                let release = list
                    .as_array()
                    .and_then(|list| {
                        list.iter()
                            .find(|r| r["tag_name"].as_str().is_some_and(|t| t.starts_with('b')))
                    })
                    .ok_or("GitHub listed no llama.cpp builds.")?;
                choose(engine, release, build, platform)
            }
            Engine::Vllm if platform.mac => self.vllm_for_a_mac().await,
            Engine::Mlx => self.mlx_for_a_mac().await,
            Engine::Vllm => {
                // `uv` delivers it, so the version is the one PyPI has.
                let uv = ask(&format!("{github}/repos/{repo}/releases/latest")).await?;
                let cpu = if arm { "aarch64" } else { "x86_64" };
                let name = format!("uv-{cpu}-unknown-linux-gnu.tar.gz");
                let asset = assets(&uv)
                    .into_iter()
                    .find(|a| a.name == name && a.sha256.is_some())
                    .ok_or_else(|| format!("uv's release has no {name} with a checksum."))?;
                let pypi = ask(&format!("{}/pypi/vllm/json", self.sources.pypi)).await?;
                let version = pypi["info"]["version"]
                    .as_str()
                    .ok_or("PyPI doesn't say vLLM's version.")?;
                Ok(Release {
                    version: version.to_owned(),
                    assets: vec![asset],
                })
            }
            Engine::Strata => {
                let release = ask(&format!("{github}/repos/{repo}/releases/latest")).await?;
                let listed = assets(&release);
                let named = |name: &str| listed.iter().find(|a| a.name == name);
                let sums = match named("SHA256SUMS.txt") {
                    Some(sums) => text(&sums.url).await?,
                    None => String::new(),
                };
                let mut installer = named("install.sh")
                    .cloned()
                    .ok_or("Strata's release has no installer.")?;
                installer.sha256 = installer.sha256.or_else(|| listed_sum(&sums, "install.sh"));
                if installer.sha256.is_none() {
                    return Err("Strata's release has no checksum for its installer.".to_owned());
                }
                Ok(Release {
                    version: tag(&release)?,
                    assets: vec![installer],
                })
            }
            Engine::Basalt => {
                // Its source at the release; GitHub publishes no checksum
                // for a source archive, which comes over HTTPS from it.
                let release = ask(&format!("{github}/repos/{repo}/releases/latest")).await?;
                let named = release["tag_name"]
                    .as_str()
                    .ok_or("A release has no tag.")?;
                Ok(Release {
                    version: tag(&release)?,
                    assets: vec![Asset {
                        name: format!("basalt-{named}.tar.gz"),
                        url: format!("{}/{repo}/tar.gz/refs/tags/{named}", self.sources.codeload),
                        size: 0,
                        sha256: None,
                    }],
                })
            }
            Engine::Ninfer => {
                // It has no releases: its source at its latest commit.
                let commits = ask(&format!("{github}/repos/{repo}/commits?per_page=1")).await?;
                let commit = &commits[0];
                let sha = commit["sha"]
                    .as_str()
                    .filter(|sha| sha.len() >= 8)
                    .ok_or("NInfer's repository has no commits to build.")?;
                // The date first, so the newest build sorts last.
                let date = commit["commit"]["committer"]["date"]
                    .as_str()
                    .unwrap_or_default();
                let date = date.split('T').next().unwrap_or_default().replace('-', "");
                Ok(Release {
                    version: format!("{date}-{}", &sha[..8]),
                    assets: vec![Asset {
                        name: format!("ninfer-{}.tar.gz", &sha[..8]),
                        url: format!("{}/{repo}/tar.gz/{sha}", self.sources.codeload),
                        size: 0,
                        sha256: None,
                    }],
                })
            }
        }
    }

    /// Installs `release` of `engine`: downloads, checks and unpacks it,
    /// builds it where it comes as source, then makes it the version used
    /// and removes older ones. Dropping the stream stops it.
    pub fn install(
        &self,
        engine: Engine,
        release: Release,
    ) -> impl Stream<Item = Install> + Send + 'static {
        let start = Run::Start(Box::new((self.clone(), engine, release)));
        futures_util::stream::unfold(Some(start), |run| async move {
            let mut receiver = match run? {
                // The work runs on its own task from the first poll, and
                // stops at its next step once nobody listens.
                Run::Start(start) => {
                    let (engines, engine, release) = *start;
                    let (sender, receiver) = tokio::sync::mpsc::channel(16);
                    tokio::spawn(async move {
                        let done = install(&engines, engine, release, &sender).await;
                        let _ = sender.send(Install::Done(done)).await;
                    });
                    receiver
                }
                Run::Going(receiver) => receiver,
            };
            let step = receiver.recv().await?;
            Some((step, Some(Run::Going(receiver))))
        })
    }
}

/// An install's stream: not started, or under way.
enum Run {
    /// Not started: where, what and which release.
    Start(Box<(Engines, Engine, Release)>),
    /// Under way, telling its steps.
    Going(tokio::sync::mpsc::Receiver<Install>),
}

/// What `url` answers, as JSON.
async fn ask(url: &str) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .user_agent("harlo")
        .build()
        .map_err(|e| e.to_string())?;
    client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Couldn't ask for the newest release: {}", e.without_url()))?
        .json()
        .await
        .map_err(|e| format!("The answer about the newest release didn't read: {e}"))
}

/// What `url` answers, as text.
async fn text(url: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .user_agent("harlo")
        .build()
        .map_err(|e| e.to_string())?;
    client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Couldn't get the release's checksums: {}", e.without_url()))?
        .text()
        .await
        .map_err(|e| format!("The release's checksums didn't read: {e}"))
}

/// The tag of vLLM in `pin`, GitHub's answer about the file a Mac release
/// names it in: `v` and a version's numbers, nothing else.
fn pinned_tag(pin: &Value) -> Option<String> {
    use base64::Engine as _;

    let packed: String = pin["content"]
        .as_str()?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(packed)
        .ok()?;
    let tag = String::from_utf8(bytes).ok()?.trim().to_owned();
    let numbers = tag.strip_prefix('v')?;
    let plain = !numbers.is_empty()
        && numbers
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.');
    plain.then_some(tag)
}

/// The version GitHub's `release` is tagged with, without a leading `v`.
fn tag(release: &Value) -> Result<String, String> {
    let tag = release["tag_name"]
        .as_str()
        .ok_or("A release has no tag.")?;
    Ok(tag.trim_start_matches('v').to_owned())
}

/// The files of GitHub's `release`.
fn assets(release: &Value) -> Vec<Asset> {
    release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some(Asset {
                name: a["name"].as_str()?.to_owned(),
                url: a["browser_download_url"].as_str()?.to_owned(),
                size: a["size"].as_u64().unwrap_or(0),
                sha256: a["digest"]
                    .as_str()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_owned),
            })
        })
        .collect()
}

/// The SHA-256 a checksum file's `sums` lists for the file `name`.
fn listed_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (hash, file) = (fields.next()?, fields.next()?);
        let file = file.trim_start_matches('*').trim_start_matches("./");
        (file == name).then(|| hash.to_lowercase())
    })
}

/// Picks the files `build` needs from GitHub's `release` of Ollama or
/// llama.cpp.
fn choose(
    engine: Engine,
    release: &Value,
    build: Build,
    platform: Platform,
) -> Result<Release, String> {
    let Platform { mac, arm } = platform;
    let tag = release["tag_name"]
        .as_str()
        .ok_or("A release has no tag.")?;
    let assets = assets(release);
    let named = |test: &dyn Fn(&str) -> bool| assets.iter().find(|a| test(&a.name)).cloned();
    let cpu = if arm { "arm64" } else { "x64" };
    let wanted: Vec<Option<Asset>> = if mac {
        if engine == Engine::Ollama {
            // One archive for both kinds of Mac.
            vec![named(&|n| n == "ollama-darwin.tgz")]
        } else {
            // Its Mac build uses Metal where the processor is Apple's.
            vec![named(&|n| {
                n == format!("llama-{tag}-bin-macos-{cpu}.tar.gz")
            })]
        }
    } else if engine == Engine::Ollama {
        let base = if arm {
            "ollama-linux-arm64"
        } else {
            "ollama-linux-amd64"
        };
        let mut list = vec![named(&|n| n == format!("{base}.tar.zst"))];
        if build == Build::Rocm && !arm {
            list.push(named(&|n| n == format!("{base}-rocm.tar.zst")));
        }
        list
    } else {
        let start = format!("llama-{tag}-bin-ubuntu-");
        let end = format!("-{cpu}.tar.gz");
        let kind = |n: &str, what: &str| {
            n.strip_prefix(&start)
                .and_then(|rest| rest.strip_suffix(&end))
                .is_some_and(|middle| middle.starts_with(what))
        };
        match build {
            Build::Cuda { cuda13 } => {
                let cuda = if cuda13 { "cuda-13" } else { "cuda-12" };
                let runtime = format!("cudart-llama-{tag}-bin-ubuntu-{cuda}");
                vec![
                    named(&|n| kind(n, cuda)),
                    named(&|n| n.starts_with(&runtime) && n.ends_with(&end)),
                ]
            }
            Build::Rocm => vec![named(&|n| kind(n, "rocm"))],
            Build::Vulkan => vec![named(&|n| kind(n, "vulkan"))],
            Build::Metal | Build::Cpu => vec![named(&|n| {
                n == format!("llama-{tag}-bin-ubuntu-{cpu}.tar.gz")
            })],
        }
    };
    let assets: Option<Vec<Asset>> = wanted.into_iter().collect();
    let assets =
        assets.ok_or_else(|| format!("{} {tag} has no build for this computer.", engine.name()))?;
    Ok(Release {
        version: tag.trim_start_matches('v').to_owned(),
        assets,
    })
}

/// Downloads, checks and unpacks `release` into `engine`'s folder, and
/// builds it where it comes as source, telling `sender` how far it got.
async fn install(
    engines: &Engines,
    engine: Engine,
    release: Release,
    sender: &tokio::sync::mpsc::Sender<Install>,
) -> Result<Installed, String> {
    let home = engines.home(engine);
    let downloads = home.join("downloads");
    let total: u64 = release.assets.iter().map(|a| a.size).sum();
    let mut before = 0_u64;
    let mut archives = Vec::new();
    for asset in &release.assets {
        let path = downloads.join(&asset.name);
        let mut steps = Box::pin(
            Fetch {
                url: asset.url.clone(),
                path: path.clone(),
                size: asset.size,
                sha256: asset.sha256.clone(),
            }
            .download(),
        );
        while let Some(step) = steps.next().await {
            match step {
                Download::Progress(fraction) => {
                    // A source archive's size isn't known before it's here.
                    let step = if total == 0 {
                        Install::Step {
                            what: format!("Downloading {}'s source", engine.name()),
                            progress: None,
                            detail: String::new(),
                        }
                    } else {
                        #[expect(
                            clippy::cast_precision_loss,
                            reason = "a fraction for a progress bar; sizes are far below 2^52"
                        )]
                        let overall = (before as f64 + fraction * asset.size as f64) / total as f64;
                        Install::Downloading(overall)
                    };
                    if sender.send(step).await.is_err() {
                        // Nobody's listening: stopped.
                        return Err(build::STOPPED.to_owned());
                    }
                }
                Download::Done(result) => result?,
            }
        }
        before += asset.size;
        archives.push(path);
    }
    let _ = sender.send(Install::Unpacking).await;
    let version = release.version.clone();
    let tell = Teller::new(sender.clone(), home.join("install.log"));
    let _program: PathBuf = match engine {
        Engine::Ollama | Engine::LlamaCpp => {
            let home = home.clone();
            tokio::task::spawn_blocking(move || put_in_place(&home, engine, &version, &archives))
                .await
                .map_err(|e| format!("Unpacking stopped: {e}"))?
        }
        Engine::Vllm => build::vllm(&home, &archives, &tell).await,
        Engine::Mlx => build::mlx(&home, &archives, &version, &tell).await,
        Engine::Strata => build::strata(&home, &engines.home, &version, &archives, &tell).await,
        Engine::Basalt | Engine::Ninfer => {
            build::from_source(&home, engine, &version, &archives, &tell).await
        }
    }?;
    let _ = std::fs::remove_dir_all(&downloads);
    // What is found installed from now on is what was just made.
    engines.own(engine).ok_or_else(|| {
        format!(
            "{} installed, but its program isn't where it should be.",
            engine.name()
        )
    })
}

/// Unpacks `archives` as `version` of `engine` in `home`, makes it current
/// and removes the archives and older versions. Gives the program.
fn put_in_place(
    home: &Path,
    engine: Engine,
    version: &str,
    archives: &[PathBuf],
) -> Result<PathBuf, String> {
    let fresh = unpack_fresh(home, version, archives)?;
    let program = find_program(&fresh, engine.program(), 4)
        .ok_or_else(|| format!("The download has no {} program in it.", engine.program()))?;
    let relative = program.strip_prefix(&fresh).unwrap_or(&program).to_owned();
    let target = make_current(home, version, &fresh)?;
    Ok(target.join(relative))
}

/// Unpacks `archives` into a fresh folder of `home` for `version`, which
/// [`make_current`] then puts in place.
pub(super) fn unpack_fresh(
    home: &Path,
    version: &str,
    archives: &[PathBuf],
) -> Result<PathBuf, String> {
    let fresh = home.join(format!("{version}.unpacking"));
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh).map_err(|e| format!("Couldn't unpack: {e}"))?;
    for archive in archives {
        unpack(archive, &fresh)
            .map_err(|e| format!("Couldn't unpack {}: {e}", archive.display()))?;
    }
    Ok(fresh)
}

/// Makes the folder `fresh` the `version` used in `home`, and removes the
/// older versions. Gives where it is now.
pub(super) fn make_current(home: &Path, version: &str, fresh: &Path) -> Result<PathBuf, String> {
    let target = home.join(version);
    if fresh != target {
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(fresh, &target).map_err(|e| format!("Couldn't install: {e}"))?;
    }
    std::fs::write(home.join(CURRENT), version).map_err(|e| format!("Couldn't install: {e}"))?;
    // Older versions go; the new one is in use from now on.
    for (name, path) in versions(home) {
        if name != version {
            let _ = std::fs::remove_dir_all(path);
        }
    }
    Ok(target)
}

/// The versions installed in an engine's folder `home`: each folder named
/// as a version is, oldest first.
fn versions(home: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_owned(), entry.path())))
        .filter(|(name, _)| {
            // `0.40.17`, `v0.2.0`, `b12648`, `20261029-1882c6ad`; not the
            // servers' settings, the downloads or vLLM's own folders.
            let digits = name.trim_start_matches(['v', 'b']);
            digits.starts_with(|c: char| c.is_ascii_digit())
        })
        .collect();
    found.sort_by_key(|(name, _)| numbers(name));
    found
}

/// The version in use in an engine's folder `home`: the one its `current`
/// file names, else the newest folder there, as an earlier Harlo left it.
fn current(home: &Path) -> Option<String> {
    std::fs::read_to_string(home.join(CURRENT))
        .ok()
        .map(|version| version.trim().to_owned())
        .filter(|version| !version.is_empty())
        .or_else(|| {
            versions(home)
                .into_iter()
                .rev()
                .find(|(name, _)| !name.ends_with(".unpacking"))
                .map(|(name, _)| name)
        })
}

/// The file at `path` inside the one folder of `folder` that has it: a
/// source archive unpacks into a folder named after its commit.
pub(super) fn below(folder: &Path, path: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(path))
        .find(|candidate| candidate.is_file())
}

/// The version of the vLLM that `program` runs: on a Mac that of its
/// version for Apple's processors, which is installed beside vLLM's.
///
/// Asking the program would start Python with `PyTorch`, seconds each time.
fn vllm_version(program: &Path) -> Option<String> {
    package_version(program, "vllm_metal").or_else(|| package_version(program, "vllm"))
}

/// The version of the Python package `package` in the environment
/// `program` is in, from its `site-packages/<package>-<version>.dist-info`.
fn package_version(program: &Path, package: &str) -> Option<String> {
    let lib = program.parent()?.parent()?.join("lib");
    let prefix = format!("{package}-");
    std::fs::read_dir(lib).ok()?.flatten().find_map(|python| {
        std::fs::read_dir(python.path().join("site-packages"))
            .ok()?
            .flatten()
            .find_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.strip_prefix(&prefix)?
                    .strip_suffix(".dist-info")
                    .map(str::to_owned)
            })
    })
}

/// Unpacks a `.tar.gz` or `.tar.zst` `archive` into `folder`.
pub(super) fn unpack(archive: &Path, folder: &Path) -> std::io::Result<()> {
    let file = std::io::BufReader::new(std::fs::File::open(archive)?);
    let name = archive.to_string_lossy();
    let reader: Box<dyn std::io::Read> = if name.ends_with(".tar.zst") {
        Box::new(
            ruzstd::decoding::StreamingDecoder::new(file)
                .map_err(|e| std::io::Error::other(e.to_string()))?,
        )
    } else {
        Box::new(flate2::read::GzDecoder::new(file))
    };
    let mut tar = tar::Archive::new(reader);
    tar.set_preserve_permissions(true);
    // `unpack` keeps every entry inside `folder`.
    tar.unpack(folder)
}

/// The file called `program` in `folder` or below, `depth` folders deep at
/// most.
pub(super) fn find_program(folder: &Path, program: &str, depth: usize) -> Option<PathBuf> {
    let candidate = folder.join(program);
    if candidate.is_file() {
        return Some(candidate);
    }
    if depth == 0 {
        return None;
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    folders.sort();
    folders
        .iter()
        .find_map(|sub| find_program(sub, program, depth - 1))
}

/// The numbers in the version `version`, in turn.
fn numbers(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// Whether version `latest` is newer than `installed`: their numbers
/// compared in turn, so `b12648` > `b12600` and `0.40.17` > `0.40.9`.
#[must_use]
pub fn newer(latest: &str, installed: &str) -> bool {
    numbers(latest) > numbers(installed)
}

impl Engine {
    /// Whether its version `latest` is one to update `installed` to.
    ///
    /// `NInfer`'s versions name commits, so any other commit is its newest;
    /// the others' compare by their numbers.
    #[must_use]
    pub fn updates(self, latest: &str, installed: &str) -> bool {
        if installed.is_empty() {
            return false;
        }
        if self == Self::Ninfer {
            return latest.trim() != installed.trim();
        }
        newer(latest, installed)
    }
}
