//! Chromium's files: which, from where, and unpacking them.

// Rust guideline compliant 2026-10-09

use std::fs::File;
use std::io::{self, BufReader, Read, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};

use lzma_rust2::XzReader;

/// The build of CEF, Chromium as a library, that the browser runs on.
///
/// It follows Chromium's extended stable channel, whose versions get security
/// fixes the longest. `harlo-browser-helper` is made for the same first
/// number: within one, CEF keeps its interface as it is.
const VERSION: &str = "156.0.35";

/// The official build's archive, for this system.
#[cfg(not(target_os = "macos"))]
const URL: &str = "https://cef-builds.spotifycdn.com/cef_binary_156.0.35+gee5e2fa+chromium-156.0.8078.149_linux64_minimal.tar.xz";
#[cfg(not(target_os = "macos"))]
const SIZE: u64 = 262_448_892;
#[cfg(not(target_os = "macos"))]
const SHA256: &str = "97cfc0203daef493db706a177155d45ff086f6f34c6cf7dda9869c11f8cae663";

#[cfg(not(target_os = "macos"))]
const ROOM: u64 = 391_000_000;

#[cfg(target_os = "macos")]
const URL: &str = "https://cef-builds.spotifycdn.com/cef_binary_156.0.35+gee5e2fa+chromium-156.0.8078.149_macosarm64_minimal.tar.xz";
#[cfg(target_os = "macos")]
const SIZE: u64 = 105_549_160;
#[cfg(target_os = "macos")]
const SHA256: &str = "0e5581353f2afa0dcc514a11e64a69e3b168da04d5e85d92b8c820b69847d6fd";
#[cfg(target_os = "macos")]
const ROOM: u64 = 343_000_000;

/// Chromium itself.
#[cfg(not(target_os = "macos"))]
const LIBRARY: &str = "libcef.so";
#[cfg(target_os = "macos")]
const LIBRARY: &str = "Chromium Embedded Framework.framework/Chromium Embedded Framework";

/// An archive to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// Its address.
    pub url: &'static str,
    /// Where it goes.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256, in hex.
    pub sha256: &'static str,
}

/// Chromium's files, in a folder of Harlo's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    root: PathBuf,
}

impl Runtime {
    /// How much there is to download, in bytes.
    pub const DOWNLOAD: u64 = SIZE;

    /// The room the files take once unpacked, in bytes, about.
    pub const ON_DISK: u64 = ROOM;

    /// The files kept under `root`, a folder of their own.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder with this version's files.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.root.join(VERSION)
    }

    /// Whether this version's files are there.
    #[must_use]
    pub fn ready(&self) -> bool {
        // The folder gets its name once everything is in it.
        self.folder().join(LIBRARY).is_file()
    }

    /// What to download before [`Runtime::unpack`].
    #[must_use]
    pub fn archive(&self) -> Archive {
        Archive {
            url: URL,
            path: self.root.join(format!("{VERSION}.tar.xz")),
            size: SIZE,
            sha256: SHA256,
        }
    }

    /// Unpacks the downloaded archive and removes it, with the files of
    /// other versions. Tells `progress` how far it got, from 0 to 1; takes
    /// about a minute.
    ///
    /// # Errors
    ///
    /// Returns an error when the archive can't be read, or the files can't
    /// be written.
    pub fn unpack(&self, progress: impl FnMut(f64)) -> io::Result<()> {
        let archive = self.archive().path;
        let part = self.root.join(format!("{VERSION}.part"));
        if part.exists() {
            std::fs::remove_dir_all(&part)?;
        }
        let packed = Counted {
            from: File::open(&archive)?,
            total: std::fs::metadata(&archive)?.len().max(1),
            got: 0,
            progress,
        };
        unpack(XzReader::new(BufReader::new(packed), true), &part)?;
        if !part.join(LIBRARY).is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the archive doesn't have the browser in it",
            ));
        }
        let folder = self.folder();
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        std::fs::rename(&part, &folder)?;
        // What's left over takes room, and stops nothing.
        let _ = self.tidy();
        Ok(())
    }

    /// Removes everything here but this version's files.
    fn tidy(&self) -> io::Result<()> {
        for entry in std::fs::read_dir(&self.root)? {
            let entry = entry?;
            if entry.file_name() == VERSION {
                continue;
            }
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(entry.path())?;
            } else {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Removes Chromium's files.
    ///
    /// # Errors
    ///
    /// Returns an error when they can't be removed.
    pub fn remove(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(&self.root) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// A file being read, telling how much of it has been.
struct Counted<F> {
    from: File,
    total: u64,
    got: u64,
    progress: F,
}

impl<F: FnMut(f64)> Read for Counted<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.from.read(buf)?;
        let hundredth = |got: u64| got.saturating_mul(100) / self.total;
        let before = hundredth(self.got);
        self.got += got as u64;
        let now = hundredth(self.got);
        if now > before {
            #[expect(clippy::cast_precision_loss, reason = "at most a hundred")]
            (self.progress)((now as f64 / 100.0).min(1.0));
        }
        Ok(got)
    }
}

/// Where an archive's file at `path` goes, if it's one the browser runs
/// with: those in `Release` and `Resources`, side by side, and the notices.
fn place(path: &Path) -> Option<PathBuf> {
    // The first part is the archive's own name.
    let mut parts = path.components();
    parts.next();
    let Some(Component::Normal(first)) = parts.next() else {
        return None;
    };
    let rest = parts.as_path();
    // Every other part must be a plain name, so nothing lands outside.
    let plain = rest
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return None;
    }
    match (first.to_str()?, rest.to_str()?) {
        (notice @ ("LICENSE.txt" | "CREDITS.html"), "") => Some(notice.into()),
        // Works only when it belongs to root; the browser shuts its pages
        // in without it.
        ("Release", "chrome-sandbox") | (_, "") => None,
        ("Release" | "Resources", _) => Some(rest.to_owned()),
        _ => None,
    }
}

/// Puts an archive's files in `folder`.
fn unpack(archive: impl Read, folder: &Path) -> io::Result<()> {
    let mut archive = tar::Archive::new(archive);
    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some(place) = place(&entry.path()?) else {
            continue;
        };
        let to = folder.join(&place);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = File::create(&to)?;
        if place == Path::new(LIBRARY) {
            without_symbols(&mut entry, &mut file)?;
        } else {
            io::copy(&mut entry, &mut file)?;
        }
    }
    Ok(())
}

/// The bytes of a little-endian number at `at`.
fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// Where the parts of a 64-bit ELF file that are loaded end, read from its
/// start.
fn loaded(head: &[u8]) -> Option<u64> {
    if head.get(..6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let table = usize::try_from(u64::from_le_bytes(number(head, 32)?)).ok()?;
    let each = usize::from(u16::from_le_bytes(number(head, 54)?));
    let count = usize::from(u16::from_le_bytes(number(head, 56)?));
    let mut end = u64::try_from(table.checked_add(each.checked_mul(count)?)?).ok()?;
    for index in 0..count {
        let at = table.checked_add(index.checked_mul(each)?)?;
        let offset = u64::from_le_bytes(number(head, at.checked_add(8)?)?);
        let size = u64::from_le_bytes(number(head, at.checked_add(32)?)?);
        end = end.max(offset.checked_add(size)?);
    }
    Some(end)
}

/// Writes a library without what only a debugger reads, which comes after
/// all that's loaded: over a gigabyte of Chromium's.
fn without_symbols(from: &mut impl Read, to: &mut File) -> io::Result<()> {
    let mut head = Vec::new();
    from.take(64 * 1024).read_to_end(&mut head)?;
    let end = loaded(&head);
    to.write_all(&head)?;
    let Some(end) = end else {
        // Not as expected: kept whole.
        io::copy(from, to)?;
        return Ok(());
    };
    io::copy(&mut from.take(end.saturating_sub(head.len() as u64)), to)?;
    // The table of sections went with them: where it is, how many it has,
    // and which one names them.
    to.seek(SeekFrom::Start(40))?;
    to.write_all(&[0; 8])?;
    to.seek(SeekFrom::Start(60))?;
    to.write_all(&[0; 4])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library with one loaded part of 100 bytes, and more after it.
    fn library() -> Vec<u8> {
        let mut bytes = vec![7; 70_000];
        bytes[..120].fill(0);
        bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
        bytes[32..40].copy_from_slice(&64_u64.to_le_bytes());
        bytes[40..48].copy_from_slice(&69_000_u64.to_le_bytes());
        bytes[54..56].copy_from_slice(&56_u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&1_u16.to_le_bytes());
        bytes[60..64].copy_from_slice(&[9; 4]);
        bytes[64 + 8..64 + 16].copy_from_slice(&68_000_u64.to_le_bytes());
        bytes[64 + 32..64 + 40].copy_from_slice(&100_u64.to_le_bytes());
        bytes
    }

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (path, bytes) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, path, *bytes).expect("append");
        }
        let tar = tar.into_inner().expect("tar");
        let options = lzma_rust2::XzOptions::with_preset(0);
        let mut packer = lzma_rust2::XzWriter::new(Vec::new(), options).expect("packer");
        packer.write_all(&tar).expect("pack");
        packer.finish().expect("packed")
    }

    #[test]
    fn the_browsers_program_is_built_for_the_same_chromium() {
        // As in "name = \"cef-dll-sys\"\nversion = \"156.7.0+156.0.31\"".
        let locked = include_str!("../../../browser-helper/Cargo.lock");
        let (_, after) = locked
            .split_once("\"cef-dll-sys\"\nversion = \"")
            .expect("cef");
        let version = after.split('"').next().expect("version");
        let (_, cef) = version.split_once('+').expect("its CEF");
        let line = |version: &str| version.split('.').next().map(str::to_owned);
        assert_eq!(line(cef), line(VERSION));
        assert!(URL.contains(&format!("cef_binary_{VERSION}+")));
    }

    #[test]
    fn only_what_the_browser_runs_with_is_unpacked() {
        let folder = tempfile::tempdir().expect("folder");
        let runtime = Runtime::new(folder.path().join("browser"));
        assert!(!runtime.ready());
        std::fs::create_dir_all(folder.path().join("browser/155.0.1")).expect("old");
        let library = library();
        std::fs::write(
            runtime.archive().path,
            archive(&[
                ("cef/LICENSE.txt", b"license"),
                ("cef/include/cef_app.h", b"header"),
                (&format!("cef/Release/{LIBRARY}"), &library),
                ("cef/Release/chrome-sandbox", b"root's"),
                ("cef/Resources/icudtl.dat", b"letters"),
                ("cef/Resources/locales/en-US.pak", b"words"),
            ]),
        )
        .expect("archive");

        let mut steps = Vec::new();
        runtime.unpack(|step| steps.push(step)).expect("unpack");

        assert!(runtime.ready());
        assert!(steps.last().is_some_and(|last| *last >= 1.0));
        let here = runtime.folder();
        let mut names: Vec<_> = std::fs::read_dir(&here)
            .expect("list")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        names.sort();
        let chromium = LIBRARY.split('/').next().expect("a name");
        let mut wanted = ["LICENSE.txt", "icudtl.dat", chromium, "locales"];
        wanted.sort_unstable();
        assert_eq!(names, wanted);
        let kept = std::fs::read(here.join(LIBRARY)).expect("library");
        assert_eq!(kept.len(), 68_100);
        assert_eq!(kept[40..48], [0; 8]);
        assert_eq!(kept[60..64], [0; 4]);
        assert_eq!(kept[68_000..], library[68_000..68_100]);
        // The archive and the version before are gone.
        let left = std::fs::read_dir(folder.path().join("browser")).expect("list");
        assert_eq!(left.count(), 1);
    }

    #[test]
    fn a_broken_archive_leaves_nothing_that_looks_ready() {
        let folder = tempfile::tempdir().expect("folder");
        let runtime = Runtime::new(folder.path());
        std::fs::write(runtime.archive().path, b"not an archive").expect("write");
        runtime.unpack(|_| {}).expect_err("broken");
        assert!(!runtime.ready());
        std::fs::write(
            runtime.archive().path,
            archive(&[("cef/LICENSE.txt", b"license")]),
        )
        .expect("write");
        runtime.unpack(|_| {}).expect_err("no browser in it");
        assert!(!runtime.ready());
    }

    #[test]
    fn files_stay_in_the_folder() {
        assert_eq!(place(Path::new("cef/Release/../../x")), None);
        assert_eq!(place(Path::new("cef/Release//etc/x")), Some("etc/x".into()));
        assert_eq!(place(Path::new("cef/tests/x")), None);
    }
}
