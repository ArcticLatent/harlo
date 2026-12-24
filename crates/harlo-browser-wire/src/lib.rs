//! What Harlo's window and its browser say to each other.
//!
//! The browser runs in a process of its own, `harlo-browser-helper`. The two
//! share a pair of sockets: each message is JSON, and one can bring a frame's
//! GPU buffer or a long text along. On Linux those go as descriptors with the
//! packet; a Mac lends surfaces as Mach ports instead, beside the socket.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

mod lock;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod socket;
#[cfg(target_os = "linux")]
mod socket;
#[cfg(target_os = "macos")]
mod surface;

#[doc(inline)]
pub use lock::lock;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[doc(inline)]
pub use socket::{
    Along, Buffer, Socket, attached, end, inherited, lend, pair, receive, send, send_with,
};
#[cfg(target_os = "macos")]
#[doc(inline)]
pub use surface::Surface;

/// A tab of the browser, by its number.
pub type Tab = u32;

/// The first number of the tabs that pages open themselves; the window
/// numbers its own below it.
pub const FIRST_POPUP: Tab = 1 << 20;

/// The keys held, and the pointer's buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent keys, each held or not"
)]
pub struct Held {
    /// Shift.
    pub shift: bool,
    /// Control, or Command on a Mac.
    pub control: bool,
    /// Alt.
    pub alt: bool,
    /// The fourth one. On a Mac `control` is the Command key, which does what
    /// Control does elsewhere, and this is the Control key.
    pub meta: bool,
    /// Whether the main button is down, as in a drag.
    pub pressed: bool,
}

/// A button of the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    /// The main one.
    Left,
    /// The wheel's.
    Middle,
    /// The other one.
    Right,
}

/// What the window asks of the browser.
///
/// Places are in logical pixels of the view. Those of the pointer and the
/// keyboard go to the tab shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// The browser may reuse the buffer of the frame with this number.
    Done(u64),
    /// The view's size, and the display's scale.
    Size {
        /// Its width.
        width: i32,
        /// Its height.
        height: i32,
        /// Pixels of the display for each of the view's.
        scale: f32,
    },
    /// Whether the view is out of sight and needn't draw.
    Hidden(bool),
    /// Whether the view has the keyboard.
    Focus(bool),
    /// Opens a tab at an address.
    Open(Tab, String),
    /// Shows a tab; the others stop drawing.
    Show(Tab),
    /// Closes a tab.
    Close(Tab),
    /// Takes a tab to an address.
    Go(Tab, String),
    /// Takes a tab a page back.
    Back(Tab),
    /// Takes a tab a page forward.
    Forward(Tab),
    /// Loads a tab's page again.
    Reload(Tab),
    /// Stops loading a tab's page.
    Stop(Tab),
    /// The pointer moved, or left the view.
    Move {
        /// Where it is.
        x: i32,
        /// Where it is, from the top.
        y: i32,
        /// What's held.
        held: Held,
        /// Whether it left.
        left: bool,
    },
    /// A button went down or up.
    Press {
        /// Where the pointer is.
        x: i32,
        /// Where it is, from the top.
        y: i32,
        /// Which button.
        button: Button,
        /// Whether it went down.
        down: bool,
        /// Which click in a row this is, from 1.
        clicks: i32,
        /// What's held.
        held: Held,
    },
    /// The wheel turned.
    Wheel {
        /// Where the pointer is.
        x: i32,
        /// Where it is, from the top.
        y: i32,
        /// How far to the side.
        across: i32,
        /// How far up.
        by: i32,
        /// What's held.
        held: Held,
    },
    /// A key went down or up.
    Key {
        /// The key, as Windows numbers them.
        code: i32,
        /// What it writes, if anything.
        writes: Option<char>,
        /// Whether it went down.
        down: bool,
        /// What's held.
        held: Held,
    },
    /// Puts the text sent along in the field with the keyboard.
    Paste,
    /// Answers the question a tab's page waits on.
    Answer {
        /// The tab.
        tab: Tab,
        /// Whether the answer is yes.
        yes: bool,
        /// What was typed.
        text: String,
    },
    /// What's being written with an input method, before it's done; empty
    /// when that was given up.
    Compose(String),
    /// Shows the site in a tab larger or smaller, in hundredths, wherever
    /// it's open.
    Zoom(Tab, i32),
    /// Goes to a text in a tab's page: the first one when the text is new,
    /// else the one after or before. [`Tell::Found`] says what's there.
    Find {
        /// The tab.
        tab: Tab,
        /// The text.
        text: String,
        /// Whether to look down the page, or up.
        forward: bool,
    },
    /// Stops looking in a tab's page, and leaves what was found selected.
    EndFind(Tab),
    /// Changes the text of the field with the keyboard in a tab's page.
    Edit(Tab, Edit),
    /// Saves what's at an address in the person's downloads folder, with the
    /// sign-ins of a tab's page.
    Save(Tab, String),
    /// The files for a tab's page, whose paths come along as a JSON list;
    /// none when the person chose none.
    Chosen(Tab),
    /// Says what's under the pointer of the person pointing at a tab's page,
    /// and where what they pointed at is, as [`Tell::Pointing`]. Goes on
    /// until [`Ask::EndPoint`].
    Point {
        /// The tab.
        tab: Tab,
        /// Where the pointer is, in logical pixels; none when it's elsewhere.
        over: Option<(i32, i32)>,
        /// What was pointed at, by the numbers it was picked with.
        marks: Vec<u64>,
    },
    /// Ends what [`Ask::Point`] began.
    EndPoint(Tab),
    /// Takes down what's at a place of a tab's page, or in an area of it.
    /// [`Tell::Picked`] brings what it is.
    Pick {
        /// The tab.
        tab: Tab,
        /// Its number, the window's to choose.
        id: u64,
        /// Where, in logical pixels. One without a size is a point.
        place: Place,
    },
    /// Does something to a tab's page for an agent, if the page is of one of
    /// the sites the agent may use. [`Tell::Acted`] says how it went.
    Act {
        /// The number the answer comes back with.
        call: u64,
        /// The tab.
        tab: Tab,
        /// The sites, such as `https://example.com`.
        sites: Vec<String>,
        /// What to do.
        act: Act,
    },
    /// Ends what [`Ask::Act`] with this number does, before its next step.
    /// Nobody waits for its [`Tell::Acted`] any more.
    Halt(u64),
    /// Closes the browser and ends the helper.
    Quit,
}

/// A place in the view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// From the left.
    pub x: i32,
    /// From the top.
    pub y: i32,
    /// How wide it is.
    pub width: i32,
    /// How tall it is.
    pub height: i32,
}

/// What [`Tell::Picked`] brings along, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picked {
    /// Why it couldn't be taken down, or empty.
    pub why: String,
    /// What it is, such as a button and its name.
    pub what: String,
    /// What the page has of it: a name and a value each.
    pub about: Vec<(String, String)>,
    /// What the page is called.
    pub title: String,
    /// Where the page is, without what looks like a secret.
    pub address: String,
    /// Where it is, in pixels.
    pub place: Place,
    /// The view as a PNG in Base64; none when a secret shows in it.
    pub view: Option<String>,
}

/// What's done to a field's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    /// Takes the last change back.
    Undo,
    /// Makes it again.
    Redo,
    /// Removes what's selected.
    Delete,
    /// Selects everything, also in a page without a field.
    SelectAll,
}

/// What an agent does to a page.
///
/// There is no way to run a script of the agent's, nor to read what's in a
/// password's field or write there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Act {
    /// Waits until the page has loaded.
    Settle,
    /// Reads the page as text, with a number for each thing to act on.
    Read,
    /// Takes a picture of the part that shows.
    Picture,
    /// Clicks.
    Click(Spot),
    /// Puts text in a field in place of what's there, or chooses an entry
    /// of a list by its name.
    Fill {
        /// The field, by the number the page was read with.
        node: i64,
        /// The text.
        text: String,
    },
    /// Presses a key, one of [`KEYS`] by its name.
    Press(String),
    /// Scrolls down by so many screens, or up.
    Scroll(f64),
    /// Waits until the page shows a text.
    Wait {
        /// The text.
        text: String,
        /// How long, in seconds.
        seconds: u32,
    },
}

/// Where an agent clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spot {
    /// What the page was read with this number for.
    Node(i64),
    /// A place on the picture taken last, in its pixels.
    At {
        /// From the left.
        x: i32,
        /// From the top.
        y: i32,
    },
}

/// The keys an agent may press: the name, the key as Windows numbers them,
/// and what it writes.
///
/// None writes a letter: text goes in with [`Act::Fill`], which leaves
/// passwords alone.
pub const KEYS: &[(&str, i32, Option<char>)] = &[
    ("Enter", 13, Some('\r')),
    ("Tab", 9, Some('\t')),
    ("Escape", 27, None),
    ("Space", 32, Some(' ')),
    ("Backspace", 8, None),
    ("Delete", 46, None),
    ("ArrowLeft", 37, None),
    ("ArrowUp", 38, None),
    ("ArrowRight", 39, None),
    ("ArrowDown", 40, None),
    ("Home", 36, None),
    ("End", 35, None),
    ("PageUp", 33, None),
    ("PageDown", 34, None),
];

/// How what an agent did went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// It's done, and the page stands like this.
    Done {
        /// Where the page is.
        address: String,
        /// What it's called.
        title: String,
        /// What else there is to say, or empty.
        note: String,
    },
    /// The page as text.
    Read(String),
    /// A picture of the page, as base64 of a PNG.
    Picture {
        /// The picture.
        png: String,
        /// Its width in pixels.
        width: i32,
        /// Its height.
        height: i32,
    },
    /// Nothing was done or read: the page is of this site, which the agent
    /// may not use.
    Elsewhere(String),
    /// Why it wasn't done, for the agent.
    Failed(String),
}

/// What the browser tells the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Tell {
    /// The browser is there, and tabs can be opened.
    Ready,
    /// A frame was drawn. Its buffer comes along, lent until [`Ask::Done`].
    Frame(Frame),
    /// The browser drew on the processor: its frames can't be shared.
    NoGpu,
    /// How a tab is doing.
    Page(Page),
    /// A page opened a tab itself.
    Opened {
        /// The new one.
        tab: Tab,
        /// The page's own.
        by: Tab,
    },
    /// A tab closed, asked to or by its page.
    Closed(Tab),
    /// What the pointer should look like.
    Pointer(Pointer),
    /// The selected text, sent along.
    Selected,
    /// Whether a list hangs open over the page; its frames say so.
    Listing(bool),
    /// A page asks something, and waits for [`Ask::Answer`].
    Question {
        /// The tab.
        tab: Tab,
        /// Whether it only says something, or wants a yes or no, or text.
        kind: Question,
        /// What it says.
        text: String,
        /// The text to start from.
        default: String,
    },
    /// How a download is doing.
    Download(Download),
    /// Where what's being written with an input method starts, in pixels.
    Caret {
        /// From the view's left.
        x: i32,
        /// From its top.
        y: i32,
        /// How tall the line is.
        height: i32,
    },
    /// Where things are that [`Ask::Point`] asked after, in pixels.
    Pointing {
        /// The tab.
        tab: Tab,
        /// What's under the pointer: what it is and where.
        under: Option<(String, Place)>,
        /// What was pointed at and is still on the page, by its number.
        marks: Vec<(u64, Place)>,
    },
    /// What [`Ask::Pick`] asked for, whose [`Picked`] comes along.
    Picked(u64),
    /// The person asked for a menu where the pointer is.
    Menu(Menu),
    /// What [`Ask::Find`] found so far.
    Found {
        /// The tab.
        tab: Tab,
        /// How many there are.
        count: i32,
        /// Which of them is shown, from 1; 0 for none.
        at: i32,
    },
    /// A page wants files, and waits for [`Ask::Chosen`].
    Choose {
        /// The tab.
        tab: Tab,
        /// What it wants.
        what: Choice,
        /// The endings it takes, such as `.png`; none for any.
        endings: Vec<String>,
    },
    /// The [`Ask::Act`] with this number is over. The [`Outcome`] comes along
    /// as JSON, as it can be long.
    Acted(u64),
    /// Another browser uses the profile. The helper is about to end.
    Busy,
    /// The browser closed in good order; the helper is about to end.
    Over,
}

/// What's under the pointer when a menu is asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    /// The tab.
    pub tab: Tab,
    /// Where the link leads, or empty.
    pub link: String,
    /// Where the picture is from, or empty.
    pub image: String,
    /// Whether it's a field that can be written in.
    pub editable: bool,
    /// Whether a change can be taken back.
    pub undo: bool,
    /// Whether one taken back can be made again.
    pub redo: bool,
}

/// What files a page wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// One.
    File,
    /// One or several.
    Files,
    /// A folder, with all that's in it.
    Folder,
}

/// What a page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    /// Nothing: it says something.
    Alert,
    /// Yes or no.
    Confirm,
    /// Some text.
    Prompt,
    /// Whether to leave the page, whose changes may be lost.
    Leave,
}

/// What the pointer looks like over the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pointer {
    /// The plain arrow.
    #[default]
    Arrow,
    /// Over a link.
    Hand,
    /// Over text.
    Text,
    /// The page is busy.
    Wait,
    /// Nothing can be dropped or done here.
    Forbidden,
    /// Something can be held and moved.
    Grab,
    /// Something is being moved.
    Grabbing,
    /// A crosshair.
    Cross,
    /// A column's edge.
    Columns,
    /// A row's edge.
    Rows,
    /// None at all.
    Hidden,
}

/// A tab's page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The tab.
    pub tab: Tab,
    /// Where it is.
    pub address: String,
    /// What it's called.
    pub title: String,
    /// Whether it's loading.
    pub loading: bool,
    /// Whether there's a page to go back to.
    pub back: bool,
    /// Whether there's one to go forward to.
    pub forward: bool,
    /// How large it's shown, in hundredths; 0 while nobody knows.
    pub zoom: i32,
    /// Why it isn't shown, when it isn't.
    pub failed: Option<String>,
}

/// A download, saved in the person's downloads folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// Its number.
    pub id: u32,
    /// Where it's saved.
    pub path: String,
    /// How much has arrived, in hundredths; `None` when nobody knows.
    pub percent: Option<u8>,
    /// Whether it's all there, or `false` once it failed.
    pub done: Option<bool>,
}

/// A drawn frame: where it lies in the buffer sent along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// Counts up from 1.
    pub number: u64,
    /// The tab it's of.
    pub tab: Tab,
    /// Where a list over the page hangs, in pixels; `None` for the page.
    pub list: Option<(i32, i32)>,
    /// The buffer's width in pixels.
    pub width: u32,
    /// The buffer's height.
    pub height: u32,
    /// The part that was drawn, from the top left corner.
    pub visible: (u32, u32),
    /// Bytes from one line to the next.
    pub stride: u32,
    /// Where the picture starts in the buffer.
    pub offset: u64,
    /// How the GPU laid the pixels out.
    pub modifier: u64,
    /// Whether blue comes first.
    pub bgra: bool,
}
