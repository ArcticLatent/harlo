//! File-type icons: a drawing for a file's or a folder's name, in the
//! flavour that suits the theme.
//!
//! The drawings are the SVGs of Catppuccin's icon theme for VS Code, built
//! into the program, and which name gets which is that theme's own table;
//! `tools/file-icons.py` brings both in. [`file`] and [`folder`] pick the
//! icon for a name, and [`Icon::image`] gives its drawing in Latte for a
//! light theme or Mocha for a dark one.
//!
//! A drawing is read the first time it's asked for, and every later asking
//! gets that same image. Slint keeps no such store for images made from
//! bytes: each `Image::load_from_svg_data` reads the SVG again into an image
//! of its own, and two such images never compare equal, so a list's rows
//! would all count as changed each time they were made.

// Rust guideline compliant 2026-10-09

mod table;

use std::cell::RefCell;
use std::collections::HashMap;

use harlo_core::theme::{Rgba, Tokens};
use slint::Image;
use table::{EXTENSIONS, FILE, FILE_NAMES, FOLDER, FOLDER_NAMES, ICONS, INSIDE};

/// An icon's name in the theme, and its drawing in each flavour, as SVG.
struct Art {
    name: &'static str,
    latte: &'static [u8],
    mocha: &'static [u8],
}

/// Which of an icon's drawings suits the theme: Latte's darker colours for
/// a light one, Mocha's pastels for a dark one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flavor {
    /// For light themes.
    Latte,
    /// For dark themes.
    Mocha,
}

impl Flavor {
    /// The flavour for a theme with these colours: Latte when its background
    /// is light, Mocha when it's dark.
    ///
    /// Read from the colours themselves, so the icons are legible on
    /// whatever the theme draws them on, and change the moment it changes.
    #[must_use]
    pub fn of(tokens: &Tokens) -> Self {
        let solid = |shade: f32| Rgba {
            r: shade,
            g: shade,
            b: shade,
            a: 1.0,
        };
        let background = tokens.background_base;
        if solid(0.0).contrast(background) > solid(1.0).contrast(background) {
            Self::Latte
        } else {
            Self::Mocha
        }
    }
}

/// A file's or a folder's icon: its place in the table of drawings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Icon(u16);

thread_local! {
    /// The drawings read so far. Only the window's thread draws, and an
    /// image can't leave its thread.
    static READ: RefCell<HashMap<(Icon, Flavor), Image>> = RefCell::default();
}

impl Icon {
    /// The icon's name in the theme, such as `rust` or `folder_src_open`.
    #[must_use]
    pub fn name(self) -> &'static str {
        ICONS.get(usize::from(self.0)).map_or("", |art| art.name)
    }

    /// The icon's drawing in `flavor`, shared by everything that shows it.
    ///
    /// The SVG is read on the first call for an icon and flavour. An empty
    /// image comes back if it can't be read, which the tests rule out for
    /// every drawing built in.
    #[must_use]
    pub fn image(self, flavor: Flavor) -> Image {
        READ.with_borrow_mut(|read| {
            read.entry((self, flavor))
                .or_insert_with(|| {
                    ICONS
                        .get(usize::from(self.0))
                        .map(|art| match flavor {
                            Flavor::Latte => art.latte,
                            Flavor::Mocha => art.mocha,
                        })
                        .and_then(|svg| Image::load_from_svg_data(svg).ok())
                        .unwrap_or_default()
                })
                .clone()
        })
    }
}

/// How many drawings have been read on this thread, for tests and benchmarks.
#[must_use]
pub fn read_count() -> usize {
    READ.with_borrow(HashMap::len)
}

/// The icon in `table` for `key`, which is in order.
fn find(table: &[(&str, u16)], key: &str) -> Option<Icon> {
    table
        .binary_search_by(|(name, _)| (*name).cmp(key))
        .ok()
        .map(|at| Icon(table[at].1))
}

/// The icon for the file at `path`, by its name.
///
/// The whole name is looked for first, then what follows each of its dots,
/// the longest ending first: `app.spec.ts` is a test before it's TypeScript.
/// Names compare without regard to case. A file nothing tells gets the plain
/// page.
#[must_use]
pub fn file(path: &str) -> Icon {
    let lower = path.to_lowercase();
    let (folders, name) = lower.rsplit_once('/').unwrap_or(("", &lower));
    if let Some(icon) = find(FILE_NAMES, name) {
        return icon;
    }
    // The folder the file is directly in, for the few icons that ask.
    let folder = folders.rsplit('/').next().unwrap_or("");
    for (dot, _) in name.match_indices('.') {
        let ending = &name[dot + 1..];
        let inside = INSIDE
            .iter()
            .find(|(key, _)| key.split_once('/') == Some((folder, ending)));
        if let Some((_, icon)) = inside {
            return Icon(*icon);
        }
        if let Some(icon) = find(EXTENSIONS, ending) {
            return icon;
        }
    }
    Icon(FILE)
}

/// The icon for a folder called `name`, open or closed.
///
/// Names compare without regard to case; a folder nothing tells gets the
/// plain folder.
#[must_use]
pub fn folder(name: &str, open: bool) -> Icon {
    let closed = find(FOLDER_NAMES, &name.to_lowercase()).map_or(FOLDER, |icon| icon.0);
    // An open folder's drawing follows its closed one in the table.
    Icon(closed + u16::from(open))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_picks_its_icon() {
        for (path, icon) in [
            ("main.rs", "rust"),
            ("src/app/main.rs", "rust"),
            ("README.md", "readme"),
            ("Cargo.toml", "cargo"),
            ("Cargo.lock", "cargo-lock"),
            ("package.json", "package-json"),
            ("Dockerfile", "docker"),
            ("MAKEFILE", "makefile"),
            (".gitignore", "git"),
            ("notes.txt", "text"),
            ("photo.PNG", "image"),
            ("changes.diff", "diff"),
            ("settings.ini", "properties"),
        ] {
            assert_eq!(file(path).name(), icon, "{path}");
        }
    }

    #[test]
    fn the_longest_ending_wins() {
        // A test file is a test before it's JavaScript; a plain one isn't.
        assert_ne!(file("app.spec.js").name(), file("app.js").name());
        assert_eq!(file("archive.tar.js").name(), "javascript");
    }

    #[test]
    fn a_workflow_is_known_by_its_folder() {
        assert_eq!(file(".github/workflows/ci.yml").name(), "workflow");
        assert_eq!(file("config/ci.yml").name(), "yaml");
        assert_eq!(file("ci.yml").name(), "yaml");
    }

    #[test]
    fn what_nothing_tells_gets_the_plain_icons() {
        assert_eq!(file("mystery.zzzz").name(), "_file");
        assert_eq!(file("no-extension-here").name(), "_file");
        assert_eq!(file("").name(), "_file");
        assert_eq!(folder("some-folder", false).name(), "_folder");
        assert_eq!(folder("some-folder", true).name(), "_folder_open");
    }

    #[test]
    fn a_folder_opens_into_its_own_open_icon() {
        assert_eq!(folder("src", false).name(), "folder_src");
        assert_eq!(folder("src", true).name(), "folder_src_open");
        assert_eq!(folder("Tests", true).name(), "folder_tests_open");
        for (name, closed) in FOLDER_NAMES {
            let open = ICONS[usize::from(*closed) + 1].name;
            assert_eq!(
                open,
                format!("{}_open", ICONS[usize::from(*closed)].name),
                "{name}"
            );
        }
    }

    #[test]
    fn the_tables_are_in_order_and_name_real_icons() {
        for table in [FILE_NAMES, EXTENSIONS, INSIDE, FOLDER_NAMES] {
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
            assert!(
                table
                    .iter()
                    .all(|(_, icon)| usize::from(*icon) < ICONS.len())
            );
            assert!(table.iter().all(|(key, _)| *key == key.to_lowercase()));
        }
        assert_eq!(ICONS[usize::from(FILE)].name, "_file");
        assert_eq!(ICONS[usize::from(FOLDER)].name, "_folder");
    }

    #[test]
    fn every_drawing_reads_in_both_flavours() {
        for (at, art) in ICONS.iter().enumerate() {
            let icon = Icon(u16::try_from(at).expect("a small table"));
            for flavor in [Flavor::Latte, Flavor::Mocha] {
                // An image that couldn't be read is empty.
                let size = icon.image(flavor).size();
                assert!(
                    size.width > 0 && size.height > 0,
                    "{} {flavor:?}: {size:?}",
                    art.name
                );
            }
        }
        assert_eq!(read_count(), ICONS.len() * 2);
    }

    #[test]
    fn the_flavour_follows_the_themes_background() {
        use harlo_core::theme::{Mode, harlo};
        assert_eq!(Flavor::of(&harlo(Mode::Dark).tokens()), Flavor::Mocha);
        assert_eq!(Flavor::of(&harlo(Mode::Light).tokens()), Flavor::Latte);
    }

    #[test]
    fn an_icon_is_read_once_and_shared() {
        let before = read_count();
        let first = file("a.rs").image(Flavor::Mocha);
        assert_eq!(read_count(), before + 1, "read when first asked for");
        // The same image, not a second reading: rows that hold it compare equal.
        assert_eq!(file("b.rs").image(Flavor::Mocha), first);
        assert_eq!(read_count(), before + 1);
        // The other flavour is a drawing of its own.
        assert_ne!(file("a.rs").image(Flavor::Latte), first);
        assert_eq!(read_count(), before + 2);
    }
}
