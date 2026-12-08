//! Stand-ins for everything local models reach, for tests: the sites
//! engines and models come from, the engines' programs, and the tools that
//! build the ones built from source.
//!
//! A [`World`] serves GitHub, its source archives, `PyPI` and Hugging Face
//! from one local port ([`Sources::at`] reads them), with a release of
//! every engine whose program is a script that starts
//! `tools/fake-engine.py`, and models for each. Nothing real is downloaded,
//! built or run.
//!
//! [`Sources::at`]: harlo_core::local_models::Sources::at

// Rust guideline compliant 2026-10-09

#![allow(
    dead_code,
    reason = "each test file uses a different part of the stand-ins"
)]

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// The version of vLLM the stand-in `PyPI` has.
pub const VLLM_VERSION: &str = "0.99.1";

/// The version of Strata the stand-in GitHub has.
pub const STRATA_VERSION: &str = "0.2.9";

/// The version of Basalt the stand-in GitHub has.
pub const BASALT_VERSION: &str = "0.3.0";

/// The commit of `NInfer` the stand-in GitHub has.
pub const NINFER_COMMIT: &str = "1882c6ad00112233445566778899aabbccddeeff";

/// The version that commit is installed as.
pub const NINFER_VERSION: &str = "20261029-1882c6ad";

/// The llama.cpp build the stand-in GitHub has.
pub const LLAMACPP_VERSION: &str = "b900";

/// The version of Ollama the stand-in GitHub has.
pub const OLLAMA_VERSION: &str = "0.50.0";

/// The repository of Basalt's packs.
pub const BASALT_REPO: &str = "jesdga/Qwen3.8-Flash-Next-Basalt";

/// The pack in the format the stand-in Basalt reads.
pub const BASALT_PACK: &str = "Qwen3.8-FN-GSQ-RCO-IQ3_S_v2.basalt";

/// A pack in an older format, which isn't offered.
pub const BASALT_OLD_PACK: &str = "Qwen3.8-FN-GSQ-RCO-IQ3_S.basalt";

/// The `NInfer` model the stand-in Hugging Face has.
pub const NINFER_REPO: &str = "neroued/Qwen3.8-27B-nvfp4-NInfer";
/// A `NInfer` model published before the stand-in build serves it.
pub const NINFER_LATER_REPO: &str = "neroued/Later-9B-NInfer";

/// The model vLLM is offered by itself.
pub const VLLM_REPO: &str = "Qwen/Qwen3-8B";

/// The version of the vLLM for Apple's processors that is "installed" on
/// a Mac, and of the vLLM it names as its own.
pub const VLLM_MAC_VERSION: &str = "0.5.2";

/// The vLLM that version is made for.
pub const VLLM_MAC_CORE: &str = "0.9.1";

/// The version of MLX's server that is "installed".
pub const MLX_VERSION: &str = "0.7.3";

/// The context the models in MLX's format say is theirs.
pub const MLX_CONTEXT: u64 = 40_960;

/// A model in MLX's format, which vLLM on a Mac is offered.
pub const VLLM_MAC_REPO: &str = "mlx-community/Qwen3-8B-4bit";

/// A model in MLX's format that embeds text, which isn't one to chat with.
const MLX_EMBEDDING: &str = "mlx-community/Qwen3-Embedding-4bit";

/// One in MLX's format that needs an account.
const MLX_GATED: &str = "mlx-community/Qwen3-Gated-4bit";

/// A model vLLM is offered only when searched for.
pub const VLLM_SEARCHED: &str = "Acme/Tiny-Chat";

/// The GGUF quantizations every repository the stand-in doesn't know is
/// given a file at.
const QUANTS: [&str; 14] = [
    "Q2_K", "Q3_K_S", "Q3_K_M", "Q3_K_L", "Q4_0", "Q4_K_S", "Q4_K_M", "Q5_0", "Q5_K_S", "Q5_K_M",
    "Q6_K", "Q8_0", "F16", "BF16",
];

/// What the sites serve.
#[derive(Debug, Default)]
struct Site {
    /// The answers by exact path, with the query.
    files: HashMap<String, Vec<u8>>,
    /// The files of each Hugging Face repository.
    repos: HashMap<String, Vec<(String, Vec<u8>)>>,
    /// The repositories vLLM is offered: each with its downloads, whether
    /// it's listed without a search, and what the list says of it.
    listed: Vec<(bool, Value)>,
}

/// The stand-in sites and tools.
#[derive(Debug)]
pub struct World {
    /// Where the sites answer; what `HARLO_MODEL_SOURCES` is set to.
    pub base: String,
    /// The folder of the stand-in build tools, to put first in `PATH`.
    pub tools: PathBuf,
    /// The paths asked for, in order.
    asked: Arc<Mutex<Vec<String>>>,
    /// The scratch folder the tools are in.
    _scratch: tempfile::TempDir,
}

/// The SHA-256 of `bytes`, in hex.
#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A tar archive holding `files`, by path, as executables.
fn tar(files: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (path, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, path, text.as_bytes())
            .expect("an entry");
    }
    tar.into_inner().expect("the archive")
}

/// A `.tar.gz` holding `files`, by path, as executables.
fn tar_gz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar(files)).expect("the gzip");
    gz.finish().expect("the gzip")
}

/// The real Python, which the stand-in servers run in.
fn python() -> String {
    let found = std::process::Command::new("sh")
        .args(["-c", "command -v python3"])
        .output()
        .expect("a shell");
    let path = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    assert!(!path.is_empty(), "the stand-in engines need python3");
    path
}

/// The command that starts the stand-in engine server.
fn engine_server() -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fake-engine.py");
    let script = script.canonicalize().expect("tools/fake-engine.py");
    format!("{} -I {}", python(), script.display())
}

/// llama.cpp's `llama-server`, as a script.
fn llama_server(server: &str) -> String {
    format!(
        r#"#!/bin/sh
was="$*"; port=8080; alias=model; ctx=4096
while [ $# -gt 0 ]; do
  case "$1" in
    --port) port=$2; shift;;
    --alias) alias=$2; shift;;
    --ctx-size) ctx=$2; shift;;
  esac
  shift
done
exec {server} --port "$port" --model "$alias" --context "$ctx" --was "llama-server $was"
"#
    )
}

/// Ollama's program, as a script.
fn ollama(server: &str) -> String {
    format!(
        r#"#!/bin/sh
[ "$1" = serve ] || exit 2
exec {server} --kind ollama --port "${{OLLAMA_HOST##*:}}" --state "$HOME/ollama-models" --was "ollama $*"
"#
    )
}

/// `uv`, as a script: it makes the Python environment and "installs" a
/// `vllm` that is a script too.
fn uv(server: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  venv)
    for last; do :; done
    mkdir -p "$last/bin"
    printf '#!/bin/sh\nexit 0\n' > "$last/bin/python"
    chmod +x "$last/bin/python"
    echo "Using CPython 3.12 (stand-in)"
    ;;
  pip)
    py=""; mac=""; core=""; mlx=""
    while [ $# -gt 0 ]; do
      [ "$1" = --python ] && py=$2
      # MLX's server comes by its package's name and version.
      case "$1" in mlx-lm==*) mlx=${{1#mlx-lm==}};; esac
      # A Mac's vLLM comes as two package files.
      case "$1" in
        */vllm_metal-*.whl) mac=$(basename "$1" | cut -d- -f2);;
        */vllm-*.whl) core=$(basename "$1" | cut -d- -f2);;
      esac
      shift
    done
    env=$(dirname "$(dirname "$py")")
    # Long enough for a test to see it under way, or stop it.
    echo "Resolved 1 package"
    sleep 1
    if [ -n "$mlx" ]; then
      mkdir -p "$env/lib/python3.12/site-packages/mlx_lm-$mlx.dist-info"
      cat > "$env/bin/mlx_lm.server" <<'MLX'
#!/bin/sh
was="$*"; folder=""; port=8080
while [ $# -gt 0 ]; do
  case "$1" in
    --model) folder=$2; shift;;
    --port) port=$2; shift;;
  esac
  shift
done
[ -f "$folder/config.json" ] || {{ echo "ValueError: no config.json in $folder" >&2; exit 1; }}
# Its list of models reads a cache, and fails without one.
[ -d "$HF_HOME/hub" ] || {{ echo "CacheNotFound: no cache at $HF_HOME/hub" >&2; exit 1; }}
# It names its model by the folder, and tells no context.
exec {server} --port "$port" --model "$folder" --was "mlx_lm.server $was"
MLX
      chmod +x "$env/bin/mlx_lm.server"
      exit 0
    fi
    if [ -n "$mac" ]; then
      [ -n "$core" ] || {{ echo "error: vllm-metal needs vllm" >&2; exit 1; }}
      mkdir -p "$env/lib/python3.12/site-packages/vllm-$core.dist-info"
      mkdir -p "$env/lib/python3.12/site-packages/vllm_metal-$mac.dist-info"
    else
      mkdir -p "$env/lib/python3.12/site-packages/vllm-{VLLM_VERSION}.dist-info"
    fi
    cat > "$env/bin/vllm" <<'VLLM'
#!/bin/sh
[ "$1" = download-kernels ] && exit 0
[ "$1" = serve ] || exit 2
was="$*"; shift; folder=$1; shift
port=8000; name=model; len=auto
while [ $# -gt 0 ]; do
  case "$1" in
    --port) port=$2; shift;;
    --served-model-name) name=$2; shift;;
    --max-model-len) len=$2; shift;;
  esac
  shift
done
[ -f "$folder/config.json" ] || {{ echo "ValueError: no config.json in $folder" >&2; exit 1; }}
[ "$len" = auto ] && len=40960
exec {server} --port "$port" --model "$name" --context "$len" --was "vllm $was"
VLLM
    chmod +x "$env/bin/vllm"
    echo "Installed 1 package"
    ;;
  *) exit 2;;
esac
"#
    )
}

/// Strata's installer, as a script: it puts a `strata` in the home folder
/// whose launcher starts the server apart from itself and ends.
fn strata_installer(server: &str) -> String {
    format!(
        r#"#!/bin/sh
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/strata"
cat > "$HOME/.local/bin/strata" <<'STRATA'
#!/bin/sh
state="$HOME/.local/share/strata"
[ "$1" = launch ] || exit 2
was="$*"; shift
port=8081; model=""; family=""; ctx=0; stop=0
while [ $# -gt 0 ]; do
  case "$1" in
    --stop) stop=1;;
    --port) port=$2; shift;;
    --model) model=$2; shift;;
    --family) family=$2; shift;;
    --context) ctx=$2; shift;;
  esac
  shift
done
if [ $stop = 1 ]; then
  [ -f "$state/pid" ] && kill "$(cat "$state/pid")" 2>/dev/null
  rm -f "$state/pid"
  exit 0
fi
echo "Downloading the model files: 1.0 of 4.0 GB"
echo "Downloading the model files: 4.0 of 4.0 GB"
# In a session of its own, as the real one starts its server: setsid where
# there is one, Python's elsewhere.
apart() {{
  if command -v setsid >/dev/null; then exec setsid "$@"; fi
  exec python3 -I -c 'import os, sys; os.setsid(); os.execvp(sys.argv[1], sys.argv[1:])' "$@"
}}
apart {server} --port "$port" --model "strata-$family-$model" --context "$ctx" --was "strata $was" >/dev/null 2>&1 &
echo $! > "$state/pid"
echo "Strata is serving on 127.0.0.1:$port"
STRATA
chmod +x "$HOME/.local/bin/strata"
echo "Strata installed"
"#
    )
}

/// Basalt's source: its program is a script, and the pack format it reads
/// is in its tools as in the real one.
fn basalt_source(server: &str) -> Vec<u8> {
    let root = format!("basalt-{BASALT_VERSION}");
    let program = format!(
        r#"#!/bin/sh
[ "$1" = serve ] && [ "$2" = --config ] || exit 2
exec {server} --config-json "$3" --was "basalt $*"
"#
    );
    tar_gz(&[
        (
            &format!("{root}/CMakeLists.txt"),
            "project(basalt LANGUAGES CXX CUDA)\n",
        ),
        (&format!("{root}/requirements.txt"), "# none\n"),
        (&format!("{root}/tools/model_file.py"), "VERSION = 2\n"),
        // It numbers its settings, and takes its models as a list.
        (
            &format!("{root}/serve/config.py"),
            "CONFIG_VERSION = 2    # the config file's \"version\"\n",
        ),
        (&format!("{root}/bin/basalt"), &program),
    ])
}

/// `NInfer`'s source: "building" it puts its server, a script, where the
/// real build does.
fn ninfer_source(server: &str) -> Vec<u8> {
    let root = format!("ninfer-{}", &NINFER_COMMIT[..8]);
    let program = format!(
        r#"#!/bin/sh
[ "$1" = --config ] || exit 2
exec {server} --config-toml "$2" --was "ninfer-serve $*"
"#
    );
    let card = NINFER_REPO.rsplit('/').next().unwrap_or_default();
    tar_gz(&[
        (&format!("{root}/CMakePresets.json"), "{\"version\": 6}\n"),
        // The source has a card for each model the build serves.
        (
            &format!("{root}/model-cards/{card}/README.md"),
            "# A model this build serves\n",
        ),
        (&format!("{root}/ninfer-serve.sh"), &program),
        (
            &format!("{root}/fake-build.sh"),
            "#!/bin/sh\nmkdir -p \"$1/apps\"\ncp \"$(dirname \"$0\")/ninfer-serve.sh\" \
             \"$1/apps/ninfer-serve\"\nchmod +x \"$1/apps/ninfer-serve\"\n",
        ),
    ])
}

/// `CMake`, as a script: configuring makes the build folder, and building
/// runs the source's `fake-build.sh` where it has one.
const CMAKE: &str = r#"#!/bin/sh
if [ "$1" = --build ]; then
  dir=$2
  echo "[1/2] Building the stand-in"
  src=$dir
  while [ "$src" != / ] && [ ! -f "$src/fake-build.sh" ]; do src=$(dirname "$src"); done
  [ -f "$src/fake-build.sh" ] && sh "$src/fake-build.sh" "$dir"
  echo "[2/2] Linking the stand-in"
  exit 0
fi
src=""; build=""; preset=""
while [ $# -gt 0 ]; do
  case "$1" in
    -S) src=$2; shift;;
    -B) build=$2; shift;;
    --preset) preset=$2; shift;;
  esac
  shift
done
[ -n "$preset" ] && build="$src/build/$preset"
mkdir -p "$build"
echo "-- Configuring done"
"#;

/// A GitHub asset entry for `name` at `base`.
fn asset(base: &str, name: &str, bytes: &[u8], digest: bool) -> Value {
    json!({
        "name": name,
        "browser_download_url": format!("{base}/download/{name}"),
        "size": bytes.len(),
        "digest": digest.then(|| format!("sha256:{}", sha256(bytes))),
    })
}

/// A Basalt pack in the format `version`.
fn pack(version: u32, fill: u8) -> Vec<u8> {
    let mut bytes = b"BASALTMF".to_vec();
    bytes.extend(version.to_le_bytes());
    bytes.extend(std::iter::repeat_n(fill, 2000));
    bytes
}

impl Site {
    /// Puts `bytes` at `path`.
    fn put(&mut self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.files.insert(path.to_owned(), bytes.into());
    }

    /// Puts a download called `name`; gives its asset entry.
    fn download(&mut self, base: &str, name: &str, bytes: Vec<u8>, digest: bool) -> Value {
        let entry = asset(base, name, &bytes, digest);
        self.put(&format!("/download/{name}"), bytes);
        entry
    }

    /// The releases a Mac's vLLM comes from, at `base`: the version for
    /// Apple's processors, the file naming the vLLM it's made for, and
    /// that vLLM.
    fn mac_vllm(&mut self, base: &str) {
        let wheels: Vec<Value> = ["312", "313"]
            .iter()
            .map(|python| {
                let name = format!(
                    "vllm_metal-{VLLM_MAC_VERSION}-cp{python}-cp{python}-macosx_15_0_arm64.whl"
                );
                self.download(base, &name, name.clone().into_bytes(), true)
            })
            .collect();
        self.put(
            "/github/repos/vllm-project/vllm-metal/releases/latest",
            json!({ "tag_name": format!("v{VLLM_MAC_VERSION}"), "assets": wheels }).to_string(),
        );
        let pin = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(format!("v{VLLM_MAC_CORE}\n"))
        };
        self.put(
            &format!(
                "/github/repos/vllm-project/vllm-metal/contents/.github/vllm-release-tag.commit\
                 ?ref=v{VLLM_MAC_VERSION}"
            ),
            json!({ "encoding": "base64", "content": format!("{pin}\n") }).to_string(),
        );
        let cores: Vec<Value> = [
            format!("vllm-{VLLM_MAC_CORE}+cpu-cp38-abi3-macosx_11_0_arm64.whl"),
            format!("vllm-{VLLM_MAC_CORE}+cpu-cp38-abi3-manylinux_2_39_aarch64.whl"),
        ]
        .into_iter()
        .map(|name| self.download(base, &name, name.clone().into_bytes(), true))
        .collect();
        self.put(
            &format!("/github/repos/vllm-project/vllm/releases/tags/v{VLLM_MAC_CORE}"),
            json!({ "tag_name": format!("v{VLLM_MAC_CORE}"), "assets": cores }).to_string(),
        );
        self.put(
            "/pypi/pypi/vllm/json",
            json!({ "info": { "version": VLLM_VERSION } }).to_string(),
        );
    }

    /// The releases of every engine, at `base`.
    fn engines(&mut self, base: &str) {
        let server = engine_server();
        let cpu = if cfg!(target_arch = "aarch64") {
            ("aarch64", "arm64")
        } else {
            ("x86_64", "x64")
        };

        // llama.cpp: a build for every kind of computer.
        let tag = LLAMACPP_VERSION;
        let folder = format!("llama-{tag}/llama-server");
        let build = tar_gz(&[(&folder, &llama_server(&server))]);
        let runtime = tar_gz(&[(&format!("llama-{tag}/libcudart.so.12"), "x")]);
        let mut assets = Vec::new();
        for kind in ["cuda-12.8-", "cuda-13.5-", "vulkan-", "rocm-10.0-", ""] {
            let name = format!("llama-{tag}-bin-ubuntu-{kind}{}.tar.gz", cpu.1);
            assets.push(self.download(base, &name, build.clone(), true));
        }
        for kind in ["cuda-12.8", "cuda-13.5"] {
            let name = format!("cudart-llama-{tag}-bin-ubuntu-{kind}-{}.tar.gz", cpu.1);
            assets.push(self.download(base, &name, runtime.clone(), true));
        }
        // A Mac's build, for either of its processors.
        for mac in ["arm64", "x64"] {
            let name = format!("llama-{tag}-bin-macos-{mac}.tar.gz");
            assets.push(self.download(base, &name, build.clone(), true));
        }
        self.put(
            "/github/repos/ggml-org/llama.cpp/releases?per_page=5",
            json!([{ "tag_name": tag, "assets": assets }]).to_string(),
        );

        // Ollama.
        let archive = ruzstd::encoding::compress_to_vec(
            tar(&[("bin/ollama", &ollama(&server))]).as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        let ollama_cpu = if cpu.1 == "arm64" { "arm64" } else { "amd64" };
        let mut assets = Vec::new();
        for name in [
            format!("ollama-linux-{ollama_cpu}.tar.zst"),
            format!("ollama-linux-{ollama_cpu}-rocm.tar.zst"),
        ] {
            assets.push(self.download(base, &name, archive.clone(), false));
        }
        // A Mac's, one archive for both of its processors.
        let mac = tar_gz(&[("ollama", &ollama(&server))]);
        assets.push(self.download(base, "ollama-darwin.tgz", mac, false));
        self.put(
            "/github/repos/ollama/ollama/releases/latest",
            json!({ "tag_name": format!("v{OLLAMA_VERSION}"), "assets": assets }).to_string(),
        );

        // vLLM: `uv` from GitHub, its version from PyPI.
        let name = format!("uv-{}-unknown-linux-gnu.tar.gz", cpu.0);
        let folder = format!("uv-{}-unknown-linux-gnu/uv", cpu.0);
        let archive = tar_gz(&[(&folder, &uv(&server))]);
        let entry = self.download(base, &name, archive, true);
        // A Mac's `uv`, and its vLLM: the version for Apple's processors,
        // which names the vLLM it's made for in a file of its release.
        let mac_uv = tar_gz(&[("uv-aarch64-apple-darwin/uv", &uv(&server))]);
        let mac_uv = self.download(base, "uv-aarch64-apple-darwin.tar.gz", mac_uv, true);
        self.put(
            "/github/repos/astral-sh/uv/releases/latest",
            json!({ "tag_name": "0.9.9", "assets": [entry, mac_uv] }).to_string(),
        );
        self.mac_vllm(base);
        // MLX's server: its version from PyPI.
        self.put(
            "/pypi/pypi/mlx-lm/json",
            json!({ "info": { "version": MLX_VERSION } }).to_string(),
        );

        // Strata: its installer, with its checksum in a file beside it.
        let installer = strata_installer(&server).into_bytes();
        let sums = format!("{}  install.sh\n", sha256(&installer));
        let assets = vec![
            self.download(base, "install.sh", installer, false),
            self.download(base, "SHA256SUMS.txt", sums.into_bytes(), false),
        ];
        self.put(
            "/github/repos/Niko1221/Strata/releases/latest",
            json!({ "tag_name": format!("v{STRATA_VERSION}"), "assets": assets }).to_string(),
        );

        // Basalt and NInfer: their source.
        self.put(
            "/github/repos/jesdga95/basalt/releases/latest",
            json!({ "tag_name": format!("v{BASALT_VERSION}"), "assets": [] }).to_string(),
        );
        self.put(
            &format!("/codeload/jesdga95/basalt/tar.gz/refs/tags/v{BASALT_VERSION}"),
            basalt_source(&server),
        );
        self.put(
            "/github/repos/Neroued/ninfer/commits?per_page=1",
            json!([{
                "sha": NINFER_COMMIT,
                "commit": { "committer": { "date": "2026-10-29T08:00:00Z" } },
            }])
            .to_string(),
        );
        self.put(
            &format!("/codeload/Neroued/ninfer/tar.gz/{NINFER_COMMIT}"),
            ninfer_source(&server),
        );
    }

    /// The models of every engine.
    fn models(&mut self) {
        self.repos.insert(
            BASALT_REPO.to_owned(),
            vec![
                (BASALT_PACK.to_owned(), pack(2, b'a')),
                (
                    "Qwen3.8-FN-GSQ-RCO-IQ4_XS_v2.basalt".to_owned(),
                    [pack(2, b'b'), vec![b'b'; 500]].concat(),
                ),
                (BASALT_OLD_PACK.to_owned(), pack(1, b'c')),
                ("README.md".to_owned(), b"packs".to_vec()),
            ],
        );
        self.repos.insert(
            NINFER_REPO.to_owned(),
            vec![
                ("qwen3.8-27b-nvfp4.ninfer".to_owned(), vec![b'n'; 900]),
                (
                    "qwen3.8-27b-nvfp4.ninfer.part-0001".to_owned(),
                    vec![b'p'; 3000],
                ),
                ("README.md".to_owned(), b"a model".to_vec()),
            ],
        );
        let weights = |repo: &str, family: &str| {
            vec![
                (
                    "config.json".to_owned(),
                    json!({ "model_type": family }).to_string().into_bytes(),
                ),
                ("tokenizer.json".to_owned(), b"{}".to_vec()),
                (
                    "model-00001-of-00002.safetensors".to_owned(),
                    format!("{repo} one").into_bytes(),
                ),
                (
                    "model-00002-of-00002.safetensors".to_owned(),
                    format!("{repo} two").into_bytes(),
                ),
                ("README.md".to_owned(), b"a model".to_vec()),
                ("onnx/model.onnx".to_owned(), b"another format".to_vec()),
            ]
        };
        self.repos
            .insert(VLLM_REPO.to_owned(), weights(VLLM_REPO, "qwen3"));
        self.repos
            .insert(VLLM_SEARCHED.to_owned(), weights(VLLM_SEARCHED, "llama"));
        for repo in [VLLM_MAC_REPO, MLX_EMBEDDING, MLX_GATED] {
            let mut files = weights(repo, "qwen3");
            files[0].1 = json!({ "model_type": "qwen3", "max_position_embeddings": MLX_CONTEXT })
                .to_string()
                .into_bytes();
            self.repos.insert(repo.to_owned(), files);
        }
        let entry = |repo: &str, family: &str, downloads: u64, parameters: u64, gated: bool| {
            json!({
                "id": repo,
                "downloads": downloads,
                "gated": gated,
                "config": { "model_type": family },
                "safetensors": { "parameters": { "BF16": parameters } },
            })
        };
        self.listed = vec![
            (true, entry(VLLM_REPO, "qwen3", 900, 8_000_000_000, false)),
            // Too big for any card, and one that needs an account.
            (
                true,
                entry("Qwen/Qwen3-Huge", "qwen3", 800, 200_000_000_000, false),
            ),
            (
                true,
                entry("Qwen/Qwen3-Gated", "qwen3", 700, 1_000_000_000, true),
            ),
            (false, entry(VLLM_SEARCHED, "llama", 5, 500_000_000, false)),
        ];
    }

    /// What `repo` has: its files, or a GGUF file at every usual
    /// quantization for a repository the stand-in doesn't know.
    fn files_of(&self, repo: &str) -> Vec<(String, Vec<u8>)> {
        self.repos.get(repo).cloned().unwrap_or_else(|| {
            let name = repo.rsplit('/').next().unwrap_or(repo);
            let name = name.trim_end_matches("-GGUF");
            QUANTS
                .iter()
                .map(|quant| {
                    let file = format!("{name}-{quant}.gguf");
                    let bytes = format!("GGUF stand-in {file}").into_bytes();
                    (file, bytes)
                })
                .collect()
        })
    }

    /// What `path`, with its query, answers; `None` for a 404.
    fn answer(&self, path: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = self.files.get(path) {
            return Some(bytes.clone());
        }
        let hub = path.strip_prefix("/hub/")?;
        let (plain, query) = hub.split_once('?').unwrap_or((hub, ""));
        if plain == "api/models" {
            return Some(self.list(query).to_string().into_bytes());
        }
        if let Some(rest) = plain.strip_prefix("api/models/") {
            let repo = rest.strip_suffix("/tree/main")?;
            let tree: Vec<Value> = self
                .files_of(repo)
                .iter()
                .map(|(file, bytes)| {
                    json!({
                        "type": "file", "path": file, "size": bytes.len(),
                        "lfs": { "oid": sha256(bytes), "size": bytes.len() },
                    })
                })
                .collect();
            return Some(Value::Array(tree).to_string().into_bytes());
        }
        let (repo, file) = plain.split_once("/resolve/main/")?;
        self.files_of(repo)
            .into_iter()
            .find(|(name, _)| name == file)
            .map(|(_, bytes)| bytes)
    }

    /// The list of models Hugging Face answers a search with `query`.
    fn list(&self, query: &str) -> Value {
        let value = |key: &str| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
        };
        if value("author") == Some("neroued") {
            // One of them needs two computers linked together.
            return json!([
                { "id": NINFER_REPO },
                { "id": "neroued/GLM-5.2-NInfer" },
                { "id": NINFER_LATER_REPO },
            ]);
        }
        if value("library") == Some("mlx") {
            // Their parameters aren't counted: a packed model's are wrong.
            let entry = |repo: &str, gated: bool| {
                json!({
                    "id": repo, "downloads": 10, "gated": gated,
                    "config": { "model_type": "qwen3" },
                })
            };
            let all = [
                entry(VLLM_MAC_REPO, false),
                entry(MLX_EMBEDDING, false),
                entry(MLX_GATED, true),
            ];
            let wanted = value("search").map(|s| s.replace("%20", " ").to_lowercase());
            return all
                .into_iter()
                .filter(|entry| {
                    let id = entry["id"].as_str().unwrap_or_default().to_lowercase();
                    match &wanted {
                        Some(search) => search.split(' ').all(|word| id.contains(word)),
                        None => value("author") == Some("mlx-community"),
                    }
                })
                .collect();
        }
        let listed = self.listed.iter();
        match (value("search"), value("author")) {
            (Some(search), _) => {
                let search = search.replace("%20", " ").to_lowercase();
                listed
                    .filter(|(_, entry)| {
                        let id = entry["id"].as_str().unwrap_or_default().to_lowercase();
                        search.split(' ').all(|word| id.contains(word))
                    })
                    .map(|(_, entry)| entry.clone())
                    .collect()
            }
            (None, Some("Qwen")) => listed
                .filter(|(by_itself, _)| *by_itself)
                .map(|(_, entry)| entry.clone())
                .collect(),
            _ => json!([]),
        }
    }
}

/// Answers one request on `socket` from `site`, noting its path in `asked`.
fn answer(mut socket: std::net::TcpStream, site: &Site, asked: &Mutex<Vec<String>>) {
    let mut request = [0_u8; 8192];
    let n = socket.read(&mut request).unwrap_or(0);
    let text = String::from_utf8_lossy(&request[..n]);
    let path = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
    asked.lock().expect("the paths asked").push(path.clone());
    // A part of a file, as a download that continues asks for.
    let range = text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let bytes = name
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().strip_prefix("bytes="))??;
        let (from, to) = bytes.split_once('-')?;
        Some((from.parse::<usize>().ok()?, to.parse::<usize>().ok()))
    });
    let (status, extra, body) = match (site.answer(&path), range) {
        (None, _) => ("404 Not Found", String::new(), Vec::new()),
        (Some(body), Some((from, to))) if from < body.len() => {
            let to = to.map_or(body.len() - 1, |to| to.min(body.len() - 1));
            let extra = format!("Content-Range: bytes {from}-{to}/{}\r\n", body.len());
            ("206 Partial Content", extra, body[from..=to].to_vec())
        }
        (Some(body), _) => ("200 OK", String::new(), body),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\n{extra}\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(head.as_bytes());
    let _ = socket.write_all(&body);
}

/// Writes the script `text` as the program `name` in `folder`.
fn program(folder: &Path, name: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = folder.join(name);
    std::fs::write(&path, text).expect("a stand-in tool");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("an executable");
}

impl World {
    /// Starts the stand-in sites and writes the stand-in tools.
    ///
    /// # Panics
    ///
    /// When a port or a scratch folder can't be had, or there's no
    /// `python3` for the stand-in engines to run in.
    #[must_use]
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("its address"));
        let mut site = Site::default();
        site.engines(&base);
        site.models();
        let site = Arc::new(site);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&asked);
        std::thread::spawn(move || {
            for socket in listener.incoming().map_while(Result::ok) {
                let (site, noted) = (Arc::clone(&site), Arc::clone(&noted));
                std::thread::spawn(move || answer(socket, &site, &noted));
            }
        });

        let scratch = tempfile::Builder::new()
            .prefix("harlo-standins.")
            .tempdir()
            .expect("a scratch folder");
        let tools = scratch.path().join("tools");
        std::fs::create_dir_all(&tools).expect("the tools folder");
        program(&tools, "cmake", CMAKE);
        for tool in ["nvcc", "ninja", "pkg-config", "g++"] {
            program(&tools, tool, "#!/bin/sh\nexit 0\n");
        }
        // Making a Python environment is a folder with a `python` in it;
        // everything else is the real Python's.
        let venv = format!(
            "#!/bin/sh\nif [ \"$1\" = -m ] && [ \"$2\" = venv ]; then\n  mkdir -p \"$3/bin\"\n  \
             printf '#!/bin/sh\\nexit 0\\n' > \"$3/bin/python\"\n  chmod +x \"$3/bin/python\"\n  \
             exit 0\nfi\nexec {} \"$@\"\n",
            python()
        );
        program(&tools, "python3", &venv);
        Self {
            base,
            tools,
            asked,
            _scratch: scratch,
        }
    }

    /// `PATH` with the stand-in tools first.
    #[must_use]
    pub fn path(&self) -> String {
        format!(
            "{}:{}",
            self.tools.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    /// The paths asked of the sites so far.
    #[must_use]
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the paths asked").clone()
    }

    /// What a server is told so it offers engines for `computer` from
    /// these sites, builds with these tools, and puts its model servers
    /// on ports from `ports` up.
    #[must_use]
    pub fn env(&self, computer: &str, ports: u16) -> Vec<(String, String)> {
        vec![
            ("HARLO_MODEL_SOURCES".to_owned(), self.base.clone()),
            ("HARLO_LOCAL_COMPUTER".to_owned(), computer.to_owned()),
            ("HARLO_LOCAL_PORT_BASE".to_owned(), ports.to_string()),
            ("PATH".to_owned(), self.path()),
        ]
    }
}

/// A computer with an RTX 5090 and plenty of memory, which every engine
/// suits, as `HARLO_LOCAL_COMPUTER` describes one.
#[must_use]
pub fn big_computer() -> String {
    json!({
        "card": { "name": "NVIDIA GeForce RTX 5090", "vramGb": 32.0, "compute": "12.0" },
        "ramGb": 96.0,
        "driver": 615,
        "diskGb": 700.0,
    })
    .to_string()
}

/// A computer with no graphics card, which only Ollama and llama.cpp run
/// on.
#[must_use]
pub fn plain_computer() -> String {
    json!({ "card": null, "ramGb": 16.0, "driver": 0, "diskGb": 100.0 }).to_string()
}

/// A Mac with an Apple processor, where Harlo sets up Ollama, llama.cpp
/// and vLLM.
#[must_use]
pub fn mac_computer() -> String {
    json!({ "card": null, "ramGb": 64.0, "driver": 0, "diskGb": 500.0, "mac": true }).to_string()
}

/// Seven ports in a row that nothing listens on, for a server's model
/// servers; the first of them.
///
/// # Panics
///
/// When no such run of ports is found.
#[must_use]
pub fn free_ports() -> u16 {
    static HANDED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    for _ in 0..200 {
        let first = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("a port")
            .port();
        let free = first < u16::MAX - 8
            && (first..first + 7)
                .all(|port| std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
        let mut handed = HANDED.lock().expect("the ports handed out");
        if free && !handed.iter().any(|h| first.abs_diff(*h) < 8) {
            handed.push(first);
            return first;
        }
    }
    panic!("no run of free ports");
}

/// Kills every process whose home folder is `home`: the model servers a
/// test's server started, which outlive it as they're meant to.
///
/// Told by the home folder in their environment, never by their command
/// line, so nothing outside the test is touched.
pub fn stop_all_in(home: &Path) {
    let wanted = format!("HOME={}", home.display());
    // A Mac has no `/proc`: its `ps` prints the environment of this
    // person's processes after their command lines.
    #[cfg(target_os = "macos")]
    {
        let Ok(listed) = std::process::Command::new("/bin/ps")
            .args(["-E", "-ax", "-ww", "-o", "pid=,command="])
            .output()
        else {
            return;
        };
        let own = std::process::id().to_string();
        for line in String::from_utf8_lossy(&listed.stdout).lines() {
            let mut words = line.split_whitespace();
            let Some(pid) = words.next().filter(|pid| *pid != own) else {
                continue;
            };
            if words.any(|word| word == wanted) {
                let _ = std::process::Command::new("/bin/kill")
                    .args(["-KILL", pid])
                    .status();
            }
        }
    }
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.parse::<u32>().is_err() || name == std::process::id().to_string() {
            continue;
        }
        let Ok(environment) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        let theirs = environment
            .split(|byte| *byte == 0)
            .any(|variable| variable == wanted.as_bytes());
        if theirs {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &name])
                .status();
        }
    }
}
