//! The sandbox the `shell` tool's commands run in: the kernel's Landlock
//! on Linux, its Seatbelt on macOS.
//!
//! A confined command reads and runs what is on the computer, except the
//! places that hold secrets (keys, sign-ins, browser profiles, the host's
//! own files). It changes the project, the temporary folders and tool
//! caches, and nothing else. The kernel holds the command and everything
//! it starts to that, however a path is spelled.
//!
//! Landlock only grants: no rule takes a place away again. So a hidden
//! place is left out by granting what lies beside it, at each level down
//! to it ([`grants`]). Two things follow. What is made later directly in
//! one of those levels (a new file right in the home folder) can't be
//! read by a command already running. And nothing is hidden inside a
//! folder commands may change, the temporary folders above all.
//!
//! The rules are put on by a helper: the host's own program, started with
//! [`HELPER`] as its first argument, restricts itself and then becomes the
//! command ([`enter`]). Nothing runs between `fork` and `exec` in the
//! host, and a command is confined from its first instruction. A program
//! that gains rights when started (`sudo`) doesn't gain them inside.
//!
//! Not confined: the network, and what a command reaches by talking to a
//! service of the user's (the session bus, and through it the keyring).
//! Sockets in hidden places can't be connected to on kernels that check
//! it (Landlock 9); on older ones only files are held back.
//!
//! On macOS the same lists become a Seatbelt profile ([`seatbelt`]), which
//! the helper hands to the system's `sandbox-exec` with the command.
//! Seatbelt can refuse as well as grant, so a hidden place is simply
//! refused, and what is made later is held to the same rules. Two things
//! differ there: the keychain is reached through a service and so isn't
//! hidden, and a tool that starts a sandbox of its own (`swift build`)
//! can't do that inside this one.

// Rust guideline compliant 2026-10-09

#[cfg(any(not(target_os = "macos"), test))]
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The first argument that makes the host's program confine itself and
/// run the command that follows.
pub const HELPER: &str = "confine";

/// Before a folder commands may change.
const WRITE: &str = "--write";
/// Before a place commands can't read.
const HIDE: &str = "--hide";
/// Before a place inside a hidden one that commands may read.
const SHOW: &str = "--show";
/// Before the command.
const END: &str = "--";

/// The exit code of a command that couldn't be started, as shells use it.
const NOT_STARTED: u8 = 126;

/// Under the home folder: what holds keys, credentials and sign-ins, and
/// browser profiles.
const HIDDEN_IN_HOME: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".git-credentials",
    ".password-store",
    ".npmrc",
    ".pypirc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".mozilla",
    ".thunderbird",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/gcloud",
    ".config/gh",
    ".config/hub",
    ".config/op",
    ".local/share/keyrings",
    // Other coding agents' sign-ins and sessions.
    ".claude",
    ".claude.json",
    ".codex",
    ".local/share/opencode",
    // On macOS: keychains, cookies, browser profiles, password managers.
    "Library/Keychains",
    "Library/Cookies",
    "Library/Safari",
    "Library/Containers/com.apple.Safari",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Arc",
    "Library/Application Support/Firefox",
    "Library/Thunderbird",
    "Library/Application Support/1Password",
    "Library/Group Containers/2BUA8C4S2C.com.1password",
    "Library/Application Support/Claude",
];

/// Under the user's runtime folder: sockets that let a command act as the
/// user (their keys, their containers).
const HIDDEN_IN_RUNTIME: &[&str] = &[
    "keyring",
    "gnupg",
    "gcr",
    "ssh-agent.socket",
    "docker.sock",
    "podman",
];

/// Elsewhere: the Docker daemon's socket, as good as root.
const HIDDEN_ELSEWHERE: &[&str] = &["/run/docker.sock", "/var/run/docker.sock"];

/// Where the device files are: `/dev/null` and the like are written to.
const DEVICES: &str = "/dev";

/// The folders anything may write to.
const TEMPORARY: &[&str] = &["/tmp", "/var/tmp", "/dev/shm"];

/// Under the home folder: the caches build tools write.
///
/// Of each tool's folder only what it fills. Beside it may be a sign-in
/// (Cargo's), settings its next run obeys (Gradle's, Maven's), or programs
/// the person runs by name (`~/.cargo/bin`, `~/go/bin`): a command that
/// could change those would act outside the sandbox later. Installing a
/// program for the person so asks to leave the sandbox.
const CACHES: &[&str] = &[
    ".cache",
    ".cargo/registry",
    ".cargo/git",
    ".cargo/.package-cache",
    ".cargo/.package-cache-mutate",
    ".cargo/.global-cache",
    ".rustup/downloads",
    ".rustup/tmp",
    ".npm",
    ".yarn/berry",
    ".local/share/pnpm/store",
    ".local/share/uv",
    "go/pkg",
    ".m2/repository",
    ".m2/wrapper",
    ".gradle/caches",
    ".gradle/daemon",
    ".gradle/native",
    ".gradle/notifications",
    ".gradle/wrapper",
    ".gradle/.tmp",
    ".nuget",
    ".bun/install/cache",
    // On macOS: where tools keep their caches, and what Xcode builds.
    "Library/Caches",
    "Library/pnpm/store",
    "Library/org.swift.swiftpm",
    "Library/Developer/Xcode/DerivedData",
];

/// Caches made before a command that names their tool runs (any command,
/// for an empty name). Only a folder that exists can be opened to a
/// command, so a tool's first use would fail and send the agent looking
/// for another way.
const MADE: &[(&str, &str)] = &[
    (".cache", ""),
    (".npm", "npm"),
    (".yarn/berry", "yarn"),
    (".local/share/pnpm/store", "pnpm"),
    (".local/share/uv", "uv"),
    (".m2/repository", "mvn"),
    (".m2/wrapper", "mvnw"),
    (".gradle/caches", "gradle"),
    (".gradle/daemon", "gradle"),
    (".gradle/native", "gradle"),
    (".gradle/notifications", "gradle"),
    (".gradle/wrapper", "gradle"),
    (".gradle/.tmp", "gradle"),
    (".nuget", "dotnet"),
    (".bun/install/cache", "bun"),
];

/// Variables that name caches kept elsewhere.
const CACHE_VARS: &[(&str, &[&str])] = &[
    ("XDG_CACHE_HOME", WHOLE),
    ("CARGO_TARGET_DIR", WHOLE),
    ("RUSTUP_HOME", &["downloads", "tmp"]),
    ("GOPATH", &["pkg"]),
    ("GOMODCACHE", WHOLE),
    ("GOCACHE", WHOLE),
    ("npm_config_cache", WHOLE),
    ("PNPM_HOME", &["store"]),
    ("YARN_CACHE_FOLDER", WHOLE),
    ("UV_CACHE_DIR", WHOLE),
    ("UV_TOOL_DIR", WHOLE),
    ("UV_PYTHON_INSTALL_DIR", WHOLE),
    ("PIP_CACHE_DIR", WHOLE),
    (
        "GRADLE_USER_HOME",
        &[
            "caches",
            "daemon",
            "native",
            "notifications",
            "wrapper",
            ".tmp",
        ],
    ),
    ("BUN_INSTALL", &["install/cache"]),
    ("DENO_DIR", WHOLE),
];

/// The folder a variable names, all of it.
const WHOLE: &[&str] = &[""];

/// How a turn's commands are confined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sandbox {
    /// The program that confines itself and becomes the command when its
    /// first argument is [`HELPER`]: the host's own, which calls [`enter`].
    pub helper: PathBuf,
    /// More folders commands may change.
    pub writable: Vec<PathBuf>,
    /// More places commands can't read: the host's own files.
    pub hidden: Vec<PathBuf>,
    /// Places commands may read though they lie in hidden ones.
    pub shown: Vec<PathBuf>,
}

/// What a confined command reaches, as real paths of things that exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// The folders it may change.
    pub write: Vec<PathBuf>,
    /// The places it can't read.
    pub hide: Vec<PathBuf>,
    /// The places it may read though they lie in hidden ones.
    pub show: Vec<PathBuf>,
}

/// A command's confinement, ready to start it with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confined {
    helper: PathBuf,
    reach: Reach,
}

impl Confined {
    /// A confinement to `reach`, put on by the program `helper`.
    #[must_use]
    pub fn new(helper: PathBuf, reach: Reach) -> Self {
        Self { helper, reach }
    }

    /// The program to start, and the arguments that go before the
    /// command's own program and arguments.
    pub(crate) fn wrapper(&self) -> (&Path, Vec<OsString>) {
        let mut args = vec![OsString::from(HELPER)];
        for (flag, paths) in [
            (WRITE, &self.reach.write),
            (HIDE, &self.reach.hide),
            (SHOW, &self.reach.show),
        ] {
            for path in paths {
                args.push(flag.into());
                args.push(path.clone().into_os_string());
            }
        }
        args.push(END.into());
        (&self.helper, args)
    }
}

/// Where the folders a sandbox opens and hides are looked for.
struct Places<'a> {
    /// The home folder.
    home: Option<PathBuf>,
    /// The process's variables.
    var: &'a dyn Fn(&str) -> Option<OsString>,
}

impl Sandbox {
    /// The confinement of `command`, run in `cwd`.
    ///
    /// Makes the cache folder of a tool the command names, when it isn't
    /// there yet.
    #[must_use]
    pub fn confine(&self, cwd: &Path, command: &str) -> Confined {
        let places = Places {
            home: std::env::home_dir(),
            var: &|name| std::env::var_os(name),
        };
        Confined::new(self.helper.clone(), self.reach(&places, cwd, command))
    }

    /// What `command`, run in `cwd`, reaches.
    fn reach(&self, places: &Places<'_>, cwd: &Path, command: &str) -> Reach {
        let home = places.home.as_deref();
        let mut write = Vec::new();
        if project_changes(home, cwd) {
            write.extend(repository(cwd));
        }
        write.extend(TEMPORARY.iter().map(PathBuf::from));
        if cfg!(target_os = "macos") {
            write.extend(own_temporary(places));
        }
        if let Some(home) = home {
            for (folder, tool) in MADE {
                if command.contains(tool) {
                    // (One that can't be made stays closed, as before.)
                    let _ = std::fs::create_dir_all(home.join(folder));
                }
            }
            write.extend(CACHES.iter().map(|folder| home.join(folder)));
        }
        for (name, folders) in CACHE_VARS {
            let named = (places.var)(name).map(PathBuf::from);
            if let Some(path) = named.filter(|path| path.is_absolute()) {
                write.extend(folders.iter().map(|folder| path.join(folder)));
            }
        }
        write.extend(self.writable.iter().cloned());

        let mut hide: Vec<PathBuf> = HIDDEN_ELSEWHERE.iter().map(PathBuf::from).collect();
        if let Some(home) = home {
            hide.extend(HIDDEN_IN_HOME.iter().map(|place| home.join(place)));
        }
        if let Some(runtime) = (places.var)("XDG_RUNTIME_DIR").map(PathBuf::from) {
            hide.extend(HIDDEN_IN_RUNTIME.iter().map(|place| runtime.join(place)));
        }
        hide.extend((places.var)("SSH_AUTH_SOCK").map(PathBuf::from));
        hide.extend(self.hidden.iter().cloned());
        Reach {
            write: real(write),
            hide: real(hide),
            show: real(self.shown.clone()),
        }
    }
}

/// The user's own temporary folder on macOS, which `TMPDIR` names, and
/// the cache folder the system keeps beside it.
fn own_temporary(places: &Places<'_>) -> Vec<PathBuf> {
    let Some(temporary) = (places.var)("TMPDIR").map(PathBuf::from) else {
        return Vec::new();
    };
    if !temporary.is_absolute() {
        return Vec::new();
    }
    // (`/var/folders/…/T`, with the caches in `C` beside it.)
    let caches = temporary
        .parent()
        .filter(|_| temporary.ends_with("T"))
        .map(|beside| beside.join("C"));
    core::iter::once(temporary.clone()).chain(caches).collect()
}

/// What an agent is told about its commands' sandbox, for the system
/// prompt of a session in `cwd`.
#[must_use]
pub fn told(cwd: &Path) -> String {
    let home = std::env::home_dir();
    let changeable = if project_changes(home.as_deref(), cwd) {
        format!("{}, /tmp and tool caches", project(cwd).display())
    } else {
        "/tmp and tool caches (this session works in the home folder or above it, which \
         commands only read)"
            .to_owned()
    };
    // (A tool's own sandbox can't start inside this one on macOS.)
    let nested = if cfg!(target_os = "macos") {
        " A tool that starts a sandbox of its own fails inside this one (\"sandbox_apply: \
         Operation not permitted\"): turn the tool's off where it has a switch for that \
         (`swift build --disable-sandbox`)."
    } else {
        ""
    };
    format!(
        "Shell commands run in a sandbox: they can change only {changeable}, and can't read \
         places that hold secrets (SSH keys, credentials, sign-ins, browser profiles). If a \
         command fails because of that (say, `git push` needs SSH keys), run it again with \
         outside_sandbox: true; the user is asked first.{nested}"
    )
}

/// Whether commands may change the project `cwd` is in: not when it is
/// the home folder or holds it, where everything of the user's lives.
fn project_changes(home: Option<&Path>, cwd: &Path) -> bool {
    let project = crate::tools::real_path(&project(cwd));
    !home.is_some_and(|home| crate::tools::real_path(home).starts_with(&project))
}

/// The project `cwd` is in: its repository's top folder, or `cwd`.
fn project(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|folder| folder.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}

/// The project `cwd` is in and, for a linked worktree or a submodule,
/// where git keeps what is committed there.
///
/// That place is named by the project's `.git` file, which a command may
/// write, so it counts only when it is git's own and git ties it to this
/// project: see [`kept_in`].
fn repository(cwd: &Path) -> Vec<PathBuf> {
    let project = project(cwd);
    // (Inside a `.git` folder there is no such file, and nothing to add.)
    let named = std::fs::read_to_string(project.join(".git")).ok();
    let own = named
        .as_deref()
        .and_then(|text| text.trim().strip_prefix("gitdir:"))
        .and_then(|path| std::fs::canonicalize(project.join(path.trim())).ok());
    let kept = own
        .and_then(|own| kept_in(&project, &own))
        .unwrap_or_default();
    core::iter::once(project).chain(kept).collect()
}

/// Where git keeps the checkout `project`, whose `.git` file names the
/// folder `own`; none when `own` isn't a place git made for it.
///
/// - A linked worktree's is `<repository>/worktrees/<name>`, and a file
///   `gitdir` in it names the worktree back. Git keeps the commits in the
///   repository, so that is the other folder.
/// - A submodule's is under `.git/modules` of a repository the project
///   lies in.
///
/// Both are checked against what stands outside the project, where a
/// command can't have written it.
fn kept_in(project: &Path, own: &Path) -> Option<Vec<PathBuf>> {
    let project = std::fs::canonicalize(project).ok()?;
    let above = own.parent()?;
    if above.ends_with("worktrees") {
        let back = std::fs::read_to_string(own.join("gitdir")).ok()?;
        let back = std::fs::canonicalize(own.join(back.trim())).ok()?;
        let repository = above.parent()?;
        let whole = repository.join("HEAD").is_file() && repository.join("objects").is_dir();
        return (whole && back == project.join(".git"))
            .then(|| vec![repository.to_path_buf(), own.to_path_buf()]);
    }
    let inside = project
        .ancestors()
        .skip(1)
        .any(|folder| above.starts_with(folder.join(".git/modules")));
    (inside && own.join("HEAD").is_file()).then(|| vec![own.to_path_buf()])
}

/// The real paths of those of `paths` that exist, each once.
fn real(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        if let Ok(path) = std::fs::canonicalize(&path)
            && !out.contains(&path)
        {
            out.push(path);
        }
    }
    out
}

/// What a command may do with a place.
#[cfg(any(not(target_os = "macos"), test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum May {
    /// Nothing: it's hidden.
    Nothing,
    /// Read and run.
    Read,
    /// Read, run and write to what is there: the device files.
    Use,
    /// Everything.
    Change,
}

#[cfg(any(not(target_os = "macos"), test))]
impl Reach {
    /// What a command may do with `path`.
    ///
    /// Inside a folder it may change, everything. Else as the nearest
    /// place above says: nothing in a hidden one, reading in one shown
    /// inside it, and reading anywhere else.
    fn may(&self, path: &Path) -> May {
        let within = |places: &[PathBuf]| {
            places
                .iter()
                .filter(|place| path.starts_with(place))
                .map(|place| place.components().count())
                .max()
        };
        if within(&self.write).is_some() {
            return May::Change;
        }
        match (within(&self.hide), within(&self.show)) {
            (Some(hidden), shown) if shown.is_none_or(|shown| shown < hidden) => May::Nothing,
            _ if path.starts_with(DEVICES) => May::Use,
            _ => May::Read,
        }
    }

    /// Whether something hidden lies somewhere inside `folder`.
    fn hides_in(&self, folder: &Path) -> bool {
        self.hide
            .iter()
            .any(|place| place != folder && place.starts_with(folder))
    }
}

/// The places to open to a command with `reach`, and what it may do in
/// each, there and in everything beneath.
///
/// A folder with nothing hidden inside is opened whole. One that holds a
/// hidden place isn't opened itself: each thing in it is, except the
/// hidden one, and so on down. Links aren't followed: what they lead to
/// is opened, or not, where it really is.
///
/// A folder the command may change is opened whole whatever lies in it:
/// the kernel has no way to let new things be made in a folder and keep
/// one of its things closed.
#[cfg(any(not(target_os = "macos"), test))]
#[must_use]
fn grants(reach: &Reach) -> Vec<(PathBuf, May)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    open(reach, Path::new("/"), &mut out, &mut seen);
    // What is opened further than its surroundings: the device files,
    // folders that may be changed, and what is shown inside a hidden place.
    let devices = PathBuf::from(DEVICES);
    for place in [&devices]
        .into_iter()
        .chain(&reach.write)
        .chain(&reach.show)
    {
        open(reach, place, &mut out, &mut seen);
    }
    out
}

/// Opens `path` to a command: whole, or thing by thing around what is
/// hidden in it.
#[cfg(any(not(target_os = "macos"), test))]
fn open(reach: &Reach, path: &Path, out: &mut Vec<(PathBuf, May)>, seen: &mut HashSet<PathBuf>) {
    let may = reach.may(path);
    if may == May::Nothing || !seen.insert(path.to_path_buf()) {
        return;
    }
    if may == May::Change || !reach.hides_in(path) {
        out.push((path.to_path_buf(), may));
        return;
    }
    // (A folder that can't be listed stays closed.)
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| !kind.is_symlink()) {
            open(reach, &entry.path(), out, seen);
        }
    }
}

/// Whether this system can confine commands.
#[must_use]
pub fn supported() -> bool {
    #[cfg(target_os = "macos")]
    return seatbelt::supported();
    #[cfg(not(target_os = "macos"))]
    landlocked::supported()
}

/// Confines this process as `args` say and becomes the command they end
/// with; `args` are what followed [`HELPER`] on the command line.
///
/// Returns only when that failed, with the exit code to end with; why is
/// printed for whoever reads the command's output.
#[must_use]
pub fn enter(args: impl IntoIterator<Item = OsString>) -> u8 {
    use std::os::unix::process::CommandExt as _;
    let Some((reach, command)) = parse(args) else {
        eprintln!("Harlo's sandbox was started without a command.");
        return NOT_STARTED;
    };
    let Some((program, rest)) = command.split_first() else {
        return NOT_STARTED;
    };
    let mut confined = match confined(&reach, program, rest) {
        Ok(confined) => confined,
        Err(why) => {
            eprintln!("Harlo's sandbox couldn't start, so the command didn't run: {why}");
            return NOT_STARTED;
        }
    };
    let failed = confined.exec();
    eprintln!("Couldn't start {}: {failed}", Path::new(program).display());
    NOT_STARTED
}

/// `program` with its arguments `rest`, ready to become this process and
/// held to `reach` when it does.
///
/// # Errors
///
/// Why the sandbox couldn't be put on.
#[cfg(not(target_os = "macos"))]
fn confined(
    reach: &Reach,
    program: &OsStr,
    rest: &[OsString],
) -> Result<std::process::Command, String> {
    // This process is held from here on, and so is what it becomes.
    landlocked::restrict(&grants(reach))?;
    let mut command = std::process::Command::new(program);
    command.args(rest);
    Ok(command)
}

/// `program` with its arguments `rest`, ready to become this process and
/// held to `reach` when it does.
///
/// # Errors
///
/// Why the sandbox couldn't be put on.
#[cfg(target_os = "macos")]
fn confined(
    reach: &Reach,
    program: &OsStr,
    rest: &[OsString],
) -> Result<std::process::Command, String> {
    // The system's own tool puts the profile on and becomes the command.
    let mut command = std::process::Command::new(seatbelt::TOOL);
    command.arg("-p").arg(seatbelt::profile(reach)?);
    command.arg(program).args(rest);
    Ok(command)
}

/// Reads the helper's arguments: what the command reaches, and the
/// command; none when no command follows.
fn parse(args: impl IntoIterator<Item = OsString>) -> Option<(Reach, Vec<OsString>)> {
    let mut reach = Reach::default();
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        if flag == OsStr::new(END) {
            let command: Vec<OsString> = args.collect();
            return (!command.is_empty()).then_some((reach, command));
        }
        let places = match flag.to_str()? {
            WRITE => &mut reach.write,
            HIDE => &mut reach.hide,
            SHOW => &mut reach.show,
            _ => return None,
        };
        places.push(PathBuf::from(args.next()?));
    }
    None
}

#[cfg(target_os = "linux")]
mod landlocked {
    //! The rules, given to the kernel.

    use std::path::PathBuf;

    use landlock::{
        ABI, Access as _, AccessFs, BitFlags, CompatLevel, Compatible as _, PathBeneath, PathFd,
        Ruleset, RulesetAttr as _, RulesetCreatedAttr as _,
    };

    use super::May;

    /// The newest Landlock this was written for. On an older kernel the
    /// library leaves out what that kernel doesn't know, and the rest
    /// holds.
    const NEWEST: ABI = ABI::V10;

    /// What `may` comes to, in the kernel's terms.
    fn rights(may: May) -> BitFlags<AccessFs> {
        let read = AccessFs::Execute | AccessFs::ReadFile | AccessFs::ResolveUnix;
        match may {
            May::Nothing => BitFlags::empty(),
            May::Read => read,
            May::Use => read | AccessFs::WriteFile | AccessFs::Truncate | AccessFs::IoctlDev,
            May::Change => AccessFs::from_all(NEWEST),
        }
    }

    /// Whether the kernel has Landlock, and it's on.
    pub(super) fn supported() -> bool {
        Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::Execute)
            .and_then(Ruleset::create)
            .is_ok()
    }

    /// Holds this process, and what it starts, to `grants`.
    ///
    /// On a system without Landlock nothing is held back and that is no
    /// error: the host asks [`supported`] before it promises a sandbox.
    pub(super) fn restrict(grants: &[(PathBuf, May)]) -> Result<(), String> {
        let mut rules = Ruleset::default()
            .handle_access(AccessFs::from_all(NEWEST))
            .and_then(Ruleset::create)
            .map_err(|e| e.to_string())?;
        // Every folder can be listed: names aren't the secret, and a
        // folder that only lets some of its things be read still lists.
        let everywhere = PathFd::new("/").map_err(|e| e.to_string())?;
        (&mut rules)
            .add_rule(PathBeneath::new(everywhere, AccessFs::ReadDir))
            .map_err(|e| e.to_string())?;
        for (path, may) in grants {
            // (What vanished meanwhile, or can't be opened, stays closed.)
            let Ok(place) = PathFd::new(path) else {
                continue;
            };
            let mut rights = rights(*may);
            if !path.is_dir() {
                rights &= AccessFs::from_file(NEWEST);
            }
            (&mut rules)
                .add_rule(PathBeneath::new(place, rights))
                .map_err(|e| e.to_string())?;
        }
        rules.restrict_self().map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod seatbelt {
    //! The rules, written as a Seatbelt profile.

    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};

    use super::{DEVICES, Reach};

    /// The system's tool that starts a command under a profile.
    pub(super) const TOOL: &str = "/usr/bin/sandbox-exec";

    /// Whether the system's tool is there.
    pub(super) fn supported() -> bool {
        Path::new(TOOL).exists()
    }

    /// `path` as a string in a profile.
    ///
    /// # Errors
    ///
    /// A path that isn't UTF-8 can't be written in one: rather than leave
    /// it out, which would open a hidden place, no profile is made.
    fn quoted(path: &Path) -> Result<String, String> {
        let text = path
            .to_str()
            .ok_or_else(|| format!("{} isn't a name a profile can hold", path.display()))?;
        Ok(format!(
            "\"{}\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        ))
    }

    /// The profile that holds a command to `reach`.
    ///
    /// Everything is allowed but writing; then, in a profile where the
    /// last rule that fits decides: hidden places are refused and what is
    /// shown inside them allowed, the deeper after the shallower, and the
    /// folders the command may change are opened last, whatever lies
    /// around them. Folders in hidden places can still be listed, as
    /// under Landlock: names aren't the secret.
    ///
    /// # Errors
    ///
    /// When a place has a name a profile can't hold.
    pub(super) fn profile(reach: &Reach) -> Result<String, String> {
        let mut out = String::from("(version 1)\n(allow default)\n(deny file-write*)\n");
        // The device files are written to (`/dev/null`, the terminal),
        // not made or removed.
        let devices = quoted(Path::new(DEVICES))?;
        let _ = writeln!(
            out,
            "(allow file-write-data file-ioctl (subpath {devices}))"
        );

        let mut inside: Vec<(&PathBuf, bool)> = reach
            .hide
            .iter()
            .map(|place| (place, false))
            .chain(reach.show.iter().map(|place| (place, true)))
            .collect();
        // (A place both hidden and shown stays hidden: `false` sorts last.)
        inside.sort_by_key(|(place, shown)| (place.components().count(), !shown));
        for (place, shown) in inside {
            let place = quoted(place)?;
            if shown {
                let _ = writeln!(out, "(allow file-read* (subpath {place}))");
            } else {
                let _ = writeln!(
                    out,
                    "(deny file-read* (require-all (subpath {place}) \
                     (require-not (vnode-type DIRECTORY))))\n\
                     (deny network-outbound (remote unix-socket (subpath {place})))"
                );
            }
        }
        for place in &reach.write {
            let place = quoted(place)?;
            let _ = writeln!(out, "(allow file-read* file-write* (subpath {place}))");
        }
        Ok(out)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_last_rule_that_fits_decides_so_deeper_places_come_later() {
            let reach = Reach {
                write: vec![PathBuf::from("/Users/u/data/harlo/worktrees/mine")],
                hide: vec![
                    PathBuf::from("/Users/u/data/harlo/skills/private"),
                    PathBuf::from("/Users/u/data/harlo"),
                ],
                show: vec![PathBuf::from("/Users/u/data/harlo/skills")],
            };
            let profile = profile(&reach).expect("a profile");
            let at = |rule: &str| {
                profile
                    .find(rule)
                    .unwrap_or_else(|| panic!("{rule}: {profile}"))
            };
            let closed = at("(deny file-read* (require-all (subpath \"/Users/u/data/harlo\")");
            let shown = at("(allow file-read* (subpath \"/Users/u/data/harlo/skills\"))");
            let closed_again = at(
                "(deny file-read* (require-all (subpath \"/Users/u/data/harlo/skills/private\")",
            );
            let changed = at(
                "(allow file-read* file-write* (subpath \"/Users/u/data/harlo/worktrees/mine\"))",
            );
            assert!(at("(deny file-write*)") < closed);
            assert!(closed < shown && shown < closed_again && closed_again < changed);
        }

        #[test]
        fn a_name_is_written_so_that_it_stays_one_string() {
            use std::os::unix::ffi::OsStrExt as _;

            assert_eq!(
                quoted(Path::new("/Users/u/my \"proj\\")).expect("quoted"),
                r#""/Users/u/my \"proj\\""#
            );
            let odd = Path::new(std::ffi::OsStr::from_bytes(b"/Users/u/\xff"));
            let reach = Reach {
                hide: vec![odd.to_path_buf()],
                ..Reach::default()
            };
            // Not left out: a profile without it would open the place.
            profile(&reach).expect_err("no profile");
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod landlocked {
    //! No sandbox on other systems: commands run as they did.

    use std::path::PathBuf;

    use super::May;

    pub(super) fn supported() -> bool {
        false
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the sandbox that can fail"
    )]
    pub(super) fn restrict(_grants: &[(PathBuf, May)]) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder with `things` in it: folders (ending in `/`) and
    /// files.
    fn scratch(things: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a scratch folder");
        for thing in things {
            let path = dir.path().join(thing);
            if thing.ends_with('/') {
                std::fs::create_dir_all(&path).expect("made");
            } else {
                std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
                std::fs::write(&path, "x").expect("written");
            }
        }
        dir
    }

    fn real_root(dir: &tempfile::TempDir) -> PathBuf {
        std::fs::canonicalize(dir.path()).expect("real")
    }

    #[test]
    fn a_hidden_place_is_left_out_by_opening_what_is_beside_it() {
        let dir = scratch(&[
            "home/.ssh/id",
            "home/.config/gh/hosts.yml",
            "home/.config/git/config",
            "home/notes.txt",
            "home/proj/src/",
        ]);
        let root = real_root(&dir);
        std::os::unix::fs::symlink(root.join("home/.ssh"), root.join("home/keys")).expect("link");
        let reach = Reach {
            write: vec![root.join("home/proj")],
            hide: vec![root.join("home/.ssh"), root.join("home/.config/gh")],
            show: Vec::new(),
        };
        let granted = grants(&reach);
        let may = |path: &str| {
            let path = root.join(path);
            granted
                .iter()
                .filter(|(place, _)| path.starts_with(place))
                .map(|(_, may)| *may)
                .max()
        };
        assert_eq!(may("home/.ssh/id"), None);
        assert_eq!(may("home/.config/gh/hosts.yml"), None);
        assert_eq!(may("home/.config/git/config"), Some(May::Read));
        assert_eq!(may("home/notes.txt"), Some(May::Read));
        assert_eq!(may("home/proj/src/new.rs"), Some(May::Change));
        // The link to the keys opens nothing: they are closed where they are.
        assert!(!granted.iter().any(|(place, _)| place.ends_with("keys")));
        // The folders on the way down aren't opened themselves.
        for folder in ["home", "home/.config"] {
            assert!(!granted.iter().any(|(place, _)| *place == root.join(folder)));
        }
        assert!(granted.contains(&(PathBuf::from("/usr"), May::Read)));
        assert!(granted.contains(&(PathBuf::from("/dev"), May::Use)));
    }

    #[test]
    fn the_deepest_place_decides_except_inside_what_may_be_changed() {
        let dir = scratch(&[
            "data/harlo/server.db",
            "data/harlo/worktrees/mine/a.rs",
            "data/harlo/skills/review/SKILL.md",
            "proj/.env",
        ]);
        let root = real_root(&dir);
        let reach = Reach {
            write: vec![root.join("data/harlo/worktrees/mine"), root.join("proj")],
            hide: vec![root.join("data/harlo"), root.join("proj/.env")],
            show: vec![root.join("data/harlo/skills")],
        };
        assert_eq!(reach.may(&root.join("data/harlo/server.db")), May::Nothing);
        assert_eq!(
            reach.may(&root.join("data/harlo/skills/review/SKILL.md")),
            May::Read
        );
        assert_eq!(
            reach.may(&root.join("data/harlo/worktrees/mine/a.rs")),
            May::Change
        );
        // Nothing is hidden inside a folder commands may change, and the
        // folder is opened itself: new things can be made in it.
        assert_eq!(reach.may(&root.join("proj/.env")), May::Change);
        let granted = grants(&reach);
        assert!(granted.contains(&(root.join("proj"), May::Change)));
        assert!(granted.contains(&(root.join("data/harlo/skills"), May::Read)));
        assert!(granted.contains(&(root.join("data/harlo/worktrees/mine"), May::Change)));
        assert!(
            !granted
                .iter()
                .any(|(place, _)| place.ends_with("server.db"))
        );
    }

    #[test]
    fn a_command_changes_its_project_the_temporary_folders_and_caches() {
        let dir = scratch(&[
            "home/.ssh/id",
            "home/.cargo/registry/",
            "home/.cargo/credentials.toml",
            "home/proj/.git/",
            "home/proj/src/",
            "home/own/service.json",
            "elsewhere/cache/",
        ]);
        let root = real_root(&dir);
        let home = root.join("home");
        let cache = root.join("elsewhere/cache").into_os_string();
        let places = Places {
            home: Some(home.clone()),
            var: &|name| (name == "UV_CACHE_DIR").then(|| cache.clone()),
        };
        let sandbox = Sandbox {
            helper: PathBuf::from("/proc/self/exe"),
            writable: Vec::new(),
            hidden: vec![home.join("own")],
            shown: Vec::new(),
        };
        let reach = sandbox.reach(&places, &home.join("proj/src"), "npm test");
        // The whole repository, from a folder inside it.
        assert!(reach.write.contains(&home.join("proj")));
        // (By its real path, as everything in a reach is: /tmp is a link
        // on macOS.)
        let temporary = Path::new("/tmp").canonicalize().expect("/tmp");
        assert!(reach.write.contains(&temporary));
        assert!(reach.write.contains(&home.join(".cargo/registry")));
        assert!(reach.write.contains(&root.join("elsewhere/cache")));
        // Made for the tool the command names, and for no other.
        assert!(reach.write.contains(&home.join(".npm")));
        assert!(!home.join(".yarn").exists());
        assert!(reach.hide.contains(&home.join(".ssh")));
        assert!(reach.hide.contains(&home.join(".cargo/credentials.toml")));
        assert!(reach.hide.contains(&home.join("own")));
        // What isn't there is in neither list.
        assert!(!reach.hide.contains(&home.join(".aws")));

        // A session in the home folder only reads it.
        let at_home = sandbox.reach(&places, &home, "ls");
        assert!(!at_home.write.contains(&home));
        assert!(at_home.write.contains(&temporary));
    }

    #[test]
    fn a_worktree_commits_to_the_repository_it_belongs_to() {
        let dir = scratch(&[
            "main/.git/HEAD",
            "main/.git/objects/",
            "main/.git/worktrees/side/commondir",
            "side/src/",
            "side/.git",
        ]);
        let root = real_root(&dir);
        let own = root.join("main/.git/worktrees/side");
        let named = format!("gitdir: {}\n", own.display());
        std::fs::write(root.join("side/.git"), named).expect("written");
        let back = format!("{}\n", root.join("side/.git").display());
        std::fs::write(own.join("gitdir"), back).expect("written");
        let folders = real(repository(&root.join("side/src")));
        assert_eq!(
            folders,
            [root.join("side"), root.join("main/.git"), own.clone()]
        );
    }

    #[test]
    fn a_submodule_commits_to_the_repository_it_lies_in() {
        let dir = scratch(&["main/.git/modules/lib/HEAD", "main/lib/.git"]);
        let root = real_root(&dir);
        std::fs::write(root.join("main/lib/.git"), "gitdir: ../.git/modules/lib\n")
            .expect("written");
        assert_eq!(
            real(repository(&root.join("main/lib"))),
            [root.join("main/lib"), root.join("main/.git/modules/lib")]
        );
    }

    #[test]
    fn a_forged_git_file_opens_nothing() {
        let dir = scratch(&[
            "home/.ssh/id",
            "home/proj/",
            "home/other/.git/HEAD",
            "home/other/.git/objects/",
            "home/other/.git/worktrees/side/commondir",
            "home/other/.git/worktrees/side/HEAD",
            "home/other/side/.git",
        ]);
        let root = real_root(&dir);
        let (home, proj) = (root.join("home"), root.join("home/proj"));
        let side = home.join("other/.git/worktrees/side");
        let back = home.join("other/side/.git").display().to_string();
        std::fs::write(side.join("gitdir"), back).expect("written");
        // A place a command can fill itself, naming home as the repository.
        let made = proj.join("fake/worktrees/x");
        std::fs::create_dir_all(&made).expect("made");
        std::fs::write(made.join("commondir"), &*home.to_string_lossy()).expect("written");
        std::fs::write(made.join("gitdir"), &*proj.join(".git").to_string_lossy())
            .expect("written");
        for forged in [
            home.clone(),
            home.join(".ssh"),
            home.join("other/.git"),
            side,
            made,
        ] {
            let named = format!("gitdir: {}\n", forged.display());
            std::fs::write(proj.join(".git"), named).expect("written");
            let opened = real(repository(&proj));
            assert!(
                opened.iter().all(|folder| folder.starts_with(&proj)),
                "{} opened {opened:?}",
                forged.display()
            );
        }
    }

    #[test]
    fn the_helpers_arguments_carry_what_a_command_reaches() {
        let reach = Reach {
            write: vec![PathBuf::from("/tmp"), PathBuf::from("/home/u/my proj")],
            hide: vec![PathBuf::from("/home/u/.ssh")],
            show: vec![PathBuf::from("/home/u/.claude/skills")],
        };
        let confined = Confined::new(PathBuf::from("/proc/self/exe"), reach.clone());
        let (program, mut args) = confined.wrapper();
        assert_eq!(program, Path::new("/proc/self/exe"));
        assert_eq!(args.remove(0), HELPER);
        args.extend(["bash", "-c", "echo -- hi"].map(OsString::from));
        let (read, command) = parse(args).expect("parsed");
        assert_eq!(read, reach);
        assert_eq!(command, ["bash", "-c", "echo -- hi"]);
        // Without a command there is nothing to run.
        assert_eq!(parse([OsString::from(END)]), None);
        assert_eq!(parse([OsString::from("--other")]), None);
    }
}
