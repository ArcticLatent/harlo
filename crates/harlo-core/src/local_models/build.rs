//! What installing an engine takes beyond unpacking an archive: `uv`
//! making a Python with vLLM in it, Strata's own installer, and building
//! Basalt and `NInfer` from their source with `CMake` and the CUDA toolkit.
//!
//! Each runs the engine's own tools as programs, shows what they print a
//! line at a time, and stops them, with everything they started, when
//! nobody follows the install any more.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use super::Engine;
use super::engines::{Install, below, find_program, make_current, unpack, unpack_fresh};

/// Why an install ended that was stopped.
pub(super) const STOPPED: &str = "Stopped.";

/// How often a running tool's progress is told.
const TICK: Duration = Duration::from_millis(400);

/// Where distributions put the CUDA toolkit when it isn't on `PATH`.
const CUDA_FOLDERS: [&str; 2] = ["/opt/cuda/bin", "/usr/local/cuda/bin"];

/// The package on `PyPI` that MLX's server comes in.
pub(super) const MLX_PACKAGE: &str = "mlx-lm";

/// The Python vLLM and MLX are installed into.
const VLLM_PYTHON: &str = "3.12";

/// The `CMake` preset `NInfer` is built with, and its build's folder.
const NINFER_PRESET: &str = "rtx5090-release";

/// Tells whoever follows an install how far it is, and keeps what the
/// tools printed in a log.
#[derive(Debug)]
pub(super) struct Teller {
    /// Where the steps go.
    sender: tokio::sync::mpsc::Sender<Install>,
    /// The file the tools' output is kept in.
    log: PathBuf,
}

impl Teller {
    /// A teller to `sender`, keeping output in the file `log`, which starts
    /// empty.
    pub(super) fn new(sender: tokio::sync::mpsc::Sender<Install>, log: PathBuf) -> Self {
        let _ = std::fs::write(&log, "");
        Self { sender, log }
    }

    /// Tells a step; fails once nobody follows the install.
    async fn step(&self, what: &str, progress: Option<f64>, detail: &str) -> Result<(), String> {
        let step = Install::Step {
            what: what.to_owned(),
            progress,
            detail: detail.to_owned(),
        };
        self.sender
            .send(step)
            .await
            .map_err(|_closed| STOPPED.to_owned())
    }

    /// Keeps `line` in the log.
    async fn keep(&self, line: &str) {
        let opened = tokio::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.log)
            .await;
        if let Ok(mut file) = opened {
            let _ = file.write_all(format!("{line}\n").as_bytes()).await;
        }
    }
}

/// A tool's process group, killed when this is dropped unless it ended.
#[derive(Debug)]
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            super::server::signal_group(pid, "KILL");
        }
    }
}

/// `text` without the escape sequences terminals colour it with.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // `ESC [ … letter`: skipped up to its final letter.
        if chars.next() == Some('[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

/// `PATH` with the CUDA toolkit's usual folders after it.
fn path_with_cuda() -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    format!("{path}:{}", CUDA_FOLDERS.join(":"))
}

/// Whether `program` is on `PATH`.
fn on_path(program: &str) -> bool {
    which::which(program).is_ok()
}

/// What building Basalt needs and this computer lacks: the CUDA toolkit,
/// `CMake`, a C++ compiler and Python.
pub(super) fn basalt_tools_missing() -> Vec<String> {
    let cuda = on_path("nvcc")
        || CUDA_FOLDERS
            .iter()
            .any(|folder| Path::new(folder).join("nvcc").is_file());
    let mut missing = Vec::new();
    if !cuda {
        missing.push("the CUDA toolkit (nvcc)".to_owned());
    }
    if !on_path("cmake") {
        missing.push("CMake".to_owned());
    }
    if !on_path("g++") && !on_path("clang++") {
        missing.push("a C++ compiler (g++ or clang++)".to_owned());
    }
    if !on_path("python3") {
        missing.push("Python 3".to_owned());
    }
    missing
}

/// What building `NInfer` needs and this computer lacks: the CUDA toolkit,
/// `CMake`, Ninja, a C++ compiler and the libraries it links.
pub(super) fn ninfer_tools_missing() -> Vec<String> {
    let mut missing: Vec<String> = basalt_tools_missing()
        .into_iter()
        .filter(|tool| tool != "Python 3")
        .collect();
    if !on_path("ninja") {
        missing.push("Ninja".to_owned());
    }
    if !on_path("pkg-config") {
        missing.push("pkg-config".to_owned());
        return missing;
    }
    let libraries = [
        ("libjpeg", "libjpeg"),
        ("libavformat", "FFmpeg"),
        ("hwloc", "hwloc"),
        ("liburing", "liburing"),
        ("libcurl", "curl"),
    ];
    for (library, package) in libraries {
        let there = std::process::Command::new("pkg-config")
            .args(["--exists", library])
            .stdin(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !there {
            missing.push(format!("{package} (with its development files)"));
        }
    }
    missing
}

/// How far a build is, by its own count: `[ 42%] Building …` as Make
/// prints it, or `[123/456] …` as Ninja does.
fn build_progress(line: &str) -> Option<f64> {
    let inner = line.strip_prefix('[')?.split(']').next()?.trim();
    if let Some((done, all)) = inner.split_once('/') {
        let done: f64 = done.trim().parse().ok()?;
        let all: f64 = all.trim().parse().ok()?;
        Some(done / all.max(1.0))
    } else {
        let percent: f64 = inner.trim_end_matches('%').trim().parse().ok()?;
        Some(percent / 100.0)
    }
}

/// The bytes this computer has received on every network but loopback,
/// from `/proc/net/dev`.
fn received_bytes() -> u64 {
    std::fs::read_to_string("/proc/net/dev")
        .unwrap_or_default()
        .lines()
        .skip(2)
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim() != "lo")
        .filter_map(|(_, rest)| rest.split_whitespace().next()?.parse::<u64>().ok())
        .sum()
}

/// The size `uv` announces for a download, as in
/// `Downloading torch (846.1MiB)`, in bytes; 0 when the line names none.
fn announced_size(line: &str) -> u64 {
    let Some(inner) = line
        .rsplit_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
    else {
        return 0;
    };
    let split = inner
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(inner.len());
    let number: f64 = inner[..split].trim().parse().unwrap_or(0.0);
    let unit: f64 = match inner[split..].trim() {
        "GiB" => 1_073_741_824.0,
        "MiB" => 1_048_576.0,
        "KiB" => 1024.0,
        "GB" => 1e9,
        "MB" => 1e6,
        _ => return 0,
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a download's size in bytes, positive and far below 2^63"
    )]
    let bytes = (number * unit) as u64;
    bytes
}

/// How a running tool's progress is read.
enum Meter {
    /// It says nothing of how far it is.
    None,
    /// Its lines count the build's steps.
    Build,
    /// It announces its downloads' sizes, as `uv` does, and what this
    /// computer received since `started` counts against their `total`.
    Network {
        /// What this computer had received when the tool started.
        started: u64,
        /// The sizes announced so far, in bytes.
        total: u64,
    },
}

impl Meter {
    /// A meter of what this computer receives from now on.
    fn network() -> Self {
        Self::Network {
            started: received_bytes(),
            total: 0,
        }
    }

    /// Takes a `line` the tool printed; gives how far it says it is.
    fn line(&mut self, line: &str) -> Option<f64> {
        match self {
            Self::None => None,
            Self::Build => build_progress(line),
            Self::Network { total, .. } => {
                if line.starts_with("Downloading ") {
                    *total += announced_size(line);
                }
                None
            }
        }
    }

    /// How far it is now, for meters that measure between lines.
    fn now(&self) -> Option<(f64, String)> {
        let Self::Network { started, total } = self else {
            return None;
        };
        if *total == 0 {
            return None;
        }
        let got = received_bytes().saturating_sub(*started);
        #[expect(
            clippy::cast_precision_loss,
            reason = "bytes as a fraction and in GB, for people"
        )]
        let (got, total) = (got as f64, *total as f64);
        Some((
            (got / total).min(0.99),
            format!("{:.1} of {:.1} GB", got / 1e9, total / 1e9),
        ))
    }
}

/// Runs `program` with `args` and `env` as the step `what`, telling what it
/// prints and how far `meter` reads it to be.
///
/// # Errors
///
/// When it can't be started, ends badly (with its first error, else its
/// last line), or the install is stopped.
async fn run(
    tell: &Teller,
    what: &str,
    program: &Path,
    args: &[&str],
    env: &[(&str, String)],
    mut meter: Meter,
) -> Result<(), String> {
    tell.step(what, None, "").await?;
    tell.keep(&format!("$ {} {}", program.display(), args.join(" ")))
        .await;
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .env("NO_COLOR", "1")
        .env("CLICOLOR", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A group of its own, so what it starts stops with it.
        .process_group(0);
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Couldn't run {}: {e}", program.display()))?;
    let mut group = Group(child.id());
    let (lines, mut printed) = tokio::sync::mpsc::unbounded_channel::<String>();
    if let Some(out) = child.stdout.take() {
        tokio::spawn(forward(out, lines.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(forward(err, lines.clone()));
    }
    drop(lines);

    let mut tick = tokio::time::interval(TICK);
    let (mut last, mut first_error) = (String::new(), None::<String>);
    let mut progress = None;
    loop {
        tokio::select! {
            line = printed.recv() => {
                let Some(line) = line else { break };
                let line = plain(&line).trim().to_owned();
                if line.is_empty() {
                    continue;
                }
                tell.keep(&line).await;
                if first_error.is_none() && (line.contains("error") || line.contains("Error")) {
                    first_error = Some(line.clone());
                }
                if let Some(read) = meter.line(&line) {
                    progress = Some(read.clamp(0.0, 1.0));
                }
                last = line;
            }
            _ = tick.tick() => {
                let shown: String = last.chars().take(110).collect();
                let (progress, detail) = match meter.now() {
                    Some((fraction, amount)) => (Some(fraction), format!("{amount} · {shown}")),
                    None => (progress, shown),
                };
                tell.step(what, progress, &detail).await?;
            }
            () = tell.sender.closed() => return Err(STOPPED.to_owned()),
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    group.0 = None;
    if status.success() {
        return Ok(());
    }
    // A build's first error says more than its last line.
    Err(first_error.unwrap_or(if last.is_empty() {
        format!("{what} failed.")
    } else {
        last
    }))
}

/// Sends what `pipe` gives, a line at a time, to `lines`.
async fn forward(
    pipe: impl tokio::io::AsyncRead + Unpin,
    lines: tokio::sync::mpsc::UnboundedSender<String>,
) {
    let mut reader = tokio::io::BufReader::new(pipe);
    let mut buffer = Vec::new();
    // Progress bars redraw a line with carriage returns: each drawing is a
    // line of its own here.
    while let Ok(n) = reader.read_until(b'\n', &mut buffer).await {
        if n == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&buffer).into_owned();
        for part in text.split('\r') {
            if lines.send(part.to_owned()).is_err() {
                return;
            }
        }
        buffer.clear();
    }
}

/// Installs a Mac's vLLM from the package files `wheels` with `uv`, into
/// the Python `python` of `environment`: vLLM and its version for Apple's
/// processors together, then the `PyTorch` that version was made with.
async fn mac_packages(
    tell: &Teller,
    uv: &Path,
    python: &str,
    wheels: &[String],
    env: &[(&str, String)],
    environment: &Path,
) -> Result<(), String> {
    let mut install = vec!["pip", "install", "--python", python];
    install.extend(wheels.iter().map(String::as_str));
    run(
        tell,
        "Installing vLLM for Apple's processors",
        uv,
        &install,
        env,
        Meter::network(),
    )
    .await?;
    // The PyTorch it was made with, where its package says which.
    if let Some(torch) = mac_torch_list(environment) {
        run(
            tell,
            "Installing PyTorch",
            uv,
            &["pip", "install", "--python", python, "-r", &word(&torch)],
            env,
            Meter::network(),
        )
        .await?;
    }
    Ok(())
}

/// Whether `path` is a Python package to install, not an archive to
/// unpack.
fn wheel(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "whl")
}

/// The list of the `PyTorch` packages a Mac's vLLM in `environment` was
/// made with, which its own package carries.
fn mac_torch_list(environment: &Path) -> Option<PathBuf> {
    std::fs::read_dir(environment.join("lib"))
        .ok()?
        .flatten()
        .map(|python| {
            python
                .path()
                .join("site-packages/vllm_metal/requirements-torch.txt")
        })
        .find(|list| list.is_file())
}

/// `path` as text, for a tool's argument.
fn word(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A Python of an engine's own, and the `uv` that fills it.
struct Python {
    /// The `uv` program.
    uv: PathBuf,
    /// The environment's folder.
    environment: PathBuf,
    /// Where `uv` keeps what it downloads, to remove once installed.
    cache: PathBuf,
    /// What `uv` and the environment's programs run with.
    env: [(&'static str, String); 4],
}

/// Unpacks the `uv` among `archives` into `home/uv` and makes a Python of
/// its own in `home/env` for the engine called `name`.
async fn python_for(
    home: &Path,
    archives: &[PathBuf],
    name: &str,
    tell: &Teller,
) -> Result<Python, String> {
    let tools = home.join("uv");
    let unpacked = {
        let (tools, archives) = (tools.clone(), archives.to_vec());
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let _ = std::fs::remove_dir_all(&tools);
            std::fs::create_dir_all(&tools).map_err(|e| format!("Couldn't unpack: {e}"))?;
            for archive in archives.iter().filter(|a| !wheel(a)) {
                unpack(archive, &tools)
                    .map_err(|e| format!("Couldn't unpack {}: {e}", archive.display()))?;
            }
            Ok(())
        })
    };
    unpacked
        .await
        .map_err(|e| format!("Unpacking stopped: {e}"))??;
    let uv = find_program(&tools, "uv", 3).ok_or("The download has no uv program in it.")?;
    let environment = home.join("env");
    let cache = home.join("cache");
    // Harlo's uv first: a step of vLLM's own runs `uv` by name.
    let path = format!(
        "{}:{}",
        uv.parent().unwrap_or(Path::new("/")).display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let env = [
        ("PATH", path),
        ("UV_PYTHON_INSTALL_DIR", word(&home.join("python"))),
        ("UV_CACHE_DIR", word(&cache)),
        ("VIRTUAL_ENV", word(&environment)),
    ];
    run(
        tell,
        &format!("Setting up Python for {name}"),
        &uv,
        &[
            "venv",
            "--python",
            VLLM_PYTHON,
            "--managed-python",
            "--allow-existing",
            &word(&environment),
        ],
        &env,
        Meter::None,
    )
    .await?;
    Ok(Python {
        uv,
        environment,
        cache,
        env,
    })
}

/// Installs MLX's server, the version `version` of its package, in `home`
/// with the `uv` in `archives`: a Python of its own in `home/env`. Gives
/// its program.
pub(super) async fn mlx(
    home: &Path,
    archives: &[PathBuf],
    version: &str,
    tell: &Teller,
) -> Result<PathBuf, String> {
    let Python {
        uv,
        environment,
        cache,
        env,
    } = python_for(home, archives, "MLX", tell).await?;
    let python = word(&environment.join("bin").join("python"));
    run(
        tell,
        "Installing MLX",
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &python,
            &format!("{MLX_PACKAGE}=={version}"),
        ],
        &env,
        Meter::network(),
    )
    .await?;
    let _ = tokio::fs::remove_dir_all(&cache).await;
    Ok(environment.join("bin").join(Engine::Mlx.program()))
}

/// Installs vLLM in `home` with the `uv` in `archives`: a Python of its
/// own in `home/env`, with vLLM and the `PyTorch` build for the card.
/// Gives its program.
///
/// Python packages among `archives` are a Mac's: vLLM itself and its
/// version for Apple's processors, installed from those files in place of
/// `PyPI`'s vLLM.
pub(super) async fn vllm(
    home: &Path,
    archives: &[PathBuf],
    tell: &Teller,
) -> Result<PathBuf, String> {
    let Python {
        uv,
        environment,
        cache,
        env,
    } = python_for(home, archives, "vLLM", tell).await?;
    let python = word(&environment.join("bin").join("python"));
    let program = environment.join("bin").join("vllm");
    let wheels: Vec<String> = archives
        .iter()
        .filter(|a| wheel(a))
        .map(|a| word(a))
        .collect();
    if !wheels.is_empty() {
        mac_packages(tell, &uv, &python, &wheels, &env, &environment).await?;
        let _ = tokio::fs::remove_dir_all(&cache).await;
        return Ok(program);
    }
    run(
        tell,
        "Installing vLLM and PyTorch (several GB)",
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &python,
            "--upgrade-package",
            "vllm",
            "vllm",
            "--torch-backend=auto",
        ],
        &env,
        Meter::network(),
    )
    .await?;
    // Its prebuilt GPU kernels, where this vLLM has the command; else it
    // fetches them when it first starts, which isn't worth failing for.
    let kernels = run(
        tell,
        "Fetching vLLM's GPU kernels",
        &program,
        &["download-kernels"],
        &env,
        Meter::None,
    )
    .await;
    if kernels.is_err_and(|why| why == STOPPED) {
        return Err(STOPPED.to_owned());
    }
    // The downloaded wheels aren't needed once installed.
    let _ = tokio::fs::remove_dir_all(&cache).await;
    Ok(program)
}

/// Installs Strata with its own installer in `archives`, which puts it in
/// the home folder `user_home`; `home` keeps the installer and which
/// version it was. Gives its program.
pub(super) async fn strata(
    home: &Path,
    user_home: &Path,
    version: &str,
    archives: &[PathBuf],
    tell: &Teller,
) -> Result<PathBuf, String> {
    let downloaded = archives.first().ok_or("Strata's installer is missing.")?;
    let folder = home.join(version);
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|e| format!("Couldn't install: {e}"))?;
    let installer = folder.join("install.sh");
    tokio::fs::copy(downloaded, &installer)
        .await
        .map_err(|e| format!("Couldn't install: {e}"))?;
    tokio::fs::create_dir_all(user_home)
        .await
        .map_err(|e| format!("Couldn't install: {e}"))?;
    run(
        tell,
        "Running Strata's installer",
        Path::new("sh"),
        &[&word(&installer)],
        &[("HOME", word(user_home))],
        Meter::None,
    )
    .await?;
    let program = user_home.join(".local").join("bin").join("strata");
    if !program.is_file() {
        return Err("Strata's installer finished, but there's no strata program.".to_owned());
    }
    make_current(home, version, &folder)?;
    Ok(program)
}

/// How many compilers a build runs at once: one a processor.
fn jobs() -> String {
    std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .to_string()
}

/// Builds `NInfer` from `source` with its own preset. Gives its server.
async fn build_ninfer(source: &Path, tell: &Teller) -> Result<PathBuf, String> {
    let env = [("PATH", path_with_cuda())];
    let cmake = Path::new("cmake");
    run(
        tell,
        "Preparing NInfer's build",
        cmake,
        &["-S", &word(source), "--preset", NINFER_PRESET],
        &env,
        Meter::None,
    )
    .await?;
    let build = source.join("build").join(NINFER_PRESET);
    run(
        tell,
        "Building NInfer (several minutes)",
        cmake,
        &["--build", &word(&build), "-j", &jobs()],
        &env,
        Meter::Build,
    )
    .await?;
    Ok(build.join("apps").join("ninfer-serve"))
}

/// Builds Basalt from `source` and sets up the Python its server runs
/// in. Gives its program.
async fn build_basalt(source: &Path, tell: &Teller) -> Result<PathBuf, String> {
    let env = [("PATH", path_with_cuda())];
    let cmake = Path::new("cmake");
    let build = source.join("build");
    let mut configure = vec![
        "-S".to_owned(),
        word(source),
        "-B".to_owned(),
        word(&build),
        "-DCMAKE_BUILD_TYPE=Release".to_owned(),
    ];
    if on_path("ninja") {
        configure.extend(["-G".to_owned(), "Ninja".to_owned()]);
    }
    let configure: Vec<&str> = configure.iter().map(String::as_str).collect();
    run(
        tell,
        "Preparing Basalt's build",
        cmake,
        &configure,
        &env,
        Meter::None,
    )
    .await?;
    run(
        tell,
        "Building Basalt (several minutes)",
        cmake,
        &["--build", &word(&build), "-j", &jobs()],
        &env,
        Meter::Build,
    )
    .await?;
    // Its server is Python: one of its own, where `basalt serve` looks.
    let venv = source.join(".venv");
    run(
        tell,
        "Setting up Python for Basalt",
        Path::new("python3"),
        &["-m", "venv", &word(&venv)],
        &env,
        Meter::None,
    )
    .await?;
    run(
        tell,
        "Installing Basalt's server",
        &venv.join("bin").join("python"),
        &[
            "-m",
            "pip",
            "install",
            "--disable-pip-version-check",
            "-r",
            &word(&source.join("requirements.txt")),
        ],
        &env,
        Meter::None,
    )
    .await?;
    Ok(source.join("bin").join("basalt"))
}

/// Builds Basalt or `NInfer` from the source in `archives`, as `version`
/// in `home`. Gives its program.
pub(super) async fn from_source(
    home: &Path,
    engine: Engine,
    version: &str,
    archives: &[PathBuf],
    tell: &Teller,
) -> Result<PathBuf, String> {
    // Built where it stays: a build keeps the paths it was made at.
    let folder = {
        let (home, version, archives) = (home.to_owned(), version.to_owned(), archives.to_vec());
        tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
            let fresh = unpack_fresh(&home, &version, &archives)?;
            let folder = home.join(&version);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::rename(&fresh, &folder).map_err(|e| format!("Couldn't unpack: {e}"))?;
            Ok(folder)
        })
        .await
        .map_err(|e| format!("Unpacking stopped: {e}"))??
    };
    let name = engine.name();
    let marker = if engine == Engine::Ninfer {
        "CMakePresets.json"
    } else {
        "CMakeLists.txt"
    };
    let source = below(&folder, Path::new(marker))
        .and_then(|file| file.parent().map(Path::to_owned))
        .ok_or_else(|| format!("{name}'s source unpacked, but its build files aren't in it."))?;
    let program = if engine == Engine::Ninfer {
        build_ninfer(&source, tell).await?
    } else {
        build_basalt(&source, tell).await?
    };
    if !program.is_file() {
        return Err(format!("{name} built, but its program isn't there."));
    }
    make_current(home, version, &folder)?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::{announced_size, build_progress, plain};

    #[test]
    fn a_builds_own_count_is_how_far_it_is() {
        assert_eq!(build_progress("[ 42%] Building CXX object a.o"), Some(0.42));
        assert_eq!(
            build_progress("[123/246] Building CUDA object b.o"),
            Some(0.5)
        );
        assert_eq!(build_progress("-- Configuring done"), None);
        assert_eq!(build_progress("[warn] something"), None);
    }

    #[test]
    fn the_sizes_uv_announces_are_read() {
        assert_eq!(announced_size("Downloading torch (846.1MiB)"), 887_200_153);
        assert_eq!(
            announced_size("Downloading flashinfer-jit-cache (1.5GiB)"),
            1_610_612_736
        );
        assert_eq!(
            announced_size("Downloading cpython-3.12.12-linux-x86_64-gnu (download)"),
            0
        );
    }

    #[test]
    fn colour_codes_are_taken_out_of_a_tools_line() {
        assert_eq!(
            plain("\u{1b}[1m\u{1b}[32mBuilt\u{1b}[0m vllm"),
            "Built vllm"
        );
    }
}
