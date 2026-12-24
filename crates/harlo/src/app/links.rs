//! Where links lead: what an agent, a plugin or a server wrote is opened
//! only as a page in the browser or as a file in Harlo's editor.

// Rust guideline compliant 2026-10-09

use std::path::{Component, Path};

use url::Url;

use super::{App, FilesEvent, Message};
use crate::task::Task;

/// What a link opens.
///
/// Nothing else is: handed to the system, a path or an address of another
/// kind could start a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// A web page, or a mail to write.
    Page(String),
    /// A file, by its path in the folder it was named in.
    File(String),
}

impl Target {
    /// What `link` leads to from `folder`; `None` when it isn't opened.
    pub(super) fn of(link: &str, folder: &str) -> Option<Self> {
        let link = link.trim();
        if let Some(address) = page(link) {
            return Some(Self::Page(address));
        }
        // As an address of a file, so `..`, `%20` and `#L12` mean what they
        // do in one.
        let from = Url::from_directory_path(folder).ok()?;
        let path = from.join(without_line(link)).ok()?;
        if path.scheme() != "file" {
            return None;
        }
        let path = path.to_file_path().ok()?;
        let inside = path.strip_prefix(Path::new(folder)).ok()?;
        let plain = inside
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        let inside = inside.to_str()?;
        (plain && !inside.is_empty()).then(|| Self::File(inside.to_owned()))
    }
}

/// The address the browser opens for `link`: a web page's, or a mail's.
pub(super) fn page(link: &str) -> Option<String> {
    let mut url = Url::parse(link.trim()).ok()?;
    match url.scheme() {
        "http" | "https" => Some(url.into()),
        "mailto" => {
            // (Some mail programs attach a file that the rest names.)
            url.set_query(None);
            Some(url.into())
        }
        _ => None,
    }
}

/// `link` without a line's number after its file: `main.rs:12`, or with a
/// column too.
fn without_line(link: &str) -> &str {
    let mut path = link;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((before, number))
                if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                path = before;
            }
            _ => break,
        }
    }
    path
}

impl App {
    /// Opens `link`, or says why it isn't.
    pub(super) fn open_link(&mut self, link: &str) -> Task<Message> {
        let folder = self.folder();
        match Target::of(link, &folder) {
            Some(Target::Page(address)) => open_page(address),
            Some(Target::File(path)) => self.apply(Message::Files(FilesEvent::Open(path))),
            None => {
                self.send_error = Some(format!(
                    "Harlo opens web pages and files in {folder}. That link leads elsewhere: \
                     {link}"
                ));
                Task::none()
            }
        }
    }
}

/// Opens the page at `address` in the browser, when it's one: see [`page`].
pub(super) fn open_page(address: impl AsRef<str>) -> Task<Message> {
    let Some(address) = page(address.as_ref()) else {
        return Task::none();
    };
    Task::future(async move {
        // Without a browser there's nothing more to do: where it matters,
        // the address shows too.
        let _ = open::that_detached(&address);
    })
    .discard()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_opens_a_page_or_a_file_of_the_folder_and_nothing_else() {
        let of = |link| Target::of(link, "/home/ada/my app");
        let page = |address: &str| Some(Target::Page(address.to_owned()));
        let file = |path: &str| Some(Target::File(path.to_owned()));
        assert_eq!(of("https://a.dev/x?q=1#y"), page("https://a.dev/x?q=1#y"));
        assert_eq!(of(" HTTP://a.dev"), page("http://a.dev/"));
        assert_eq!(
            of("mailto:ada@a.dev?attach=/etc/passwd"),
            page("mailto:ada@a.dev")
        );
        assert_eq!(of("src/main.rs"), file("src/main.rs"));
        assert_eq!(of("./src/../main.rs"), file("main.rs"));
        assert_eq!(of("main.rs:12"), file("main.rs"));
        assert_eq!(of("src/main.rs:12:4"), file("src/main.rs"));
        assert_eq!(of("src/main.rs#L12"), file("src/main.rs"));
        assert_eq!(of("a%20b.txt"), file("a b.txt"));
        assert_eq!(of("/home/ada/my app/a.txt"), file("a.txt"));
        assert_eq!(of("file:///home/ada/my%20app/a.txt"), file("a.txt"));
        for elsewhere in [
            "/usr/share/applications/evil.desktop",
            "file:///usr/bin/true",
            "file://host/home/ada/my%20app/a.txt",
            "../other/a.txt",
            "a/../../other/a.txt",
            "steam://run/1",
            "vscode://file/x",
            "javascript:alert(1)",
            "smb://host/share",
            "",
            ".",
        ] {
            assert_eq!(of(elsewhere), None, "{elsewhere}");
        }
    }
}
