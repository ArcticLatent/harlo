//! What the browser calls: its pages' frames, names, questions and ends.

// Rust guideline compliant 2026-10-09

#![expect(
    clippy::transmute_ptr_to_ptr,
    reason = "cef-rs 156 generates reference transmutes in wrap_* macros"
)]

#[cfg(not(target_os = "macos"))]
use std::os::fd::BorrowedFd;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cef::{rc::Rc as _, *};
use harlo_browser_wire::{Ask, Choice, Download, Frame, Menu, Pointer, Question, Tab, Tell};

use crate::tabs::{Browsing, behaviour, short, windowless};

/// What the system calls a pointer's look.
#[cfg(target_os = "macos")]
type Cursor = *mut u8;
#[cfg(not(target_os = "macos"))]
type Cursor = std::os::raw::c_ulong;

/// Chromium's number for a load that another one, or the person, stopped.
const ABORTED: i32 = -3;

/// The callbacks of `tab`.
pub(crate) fn client(browsing: &Arc<Browsing>, tab: Tab) -> Client {
    let to = || Arc::clone(browsing);
    Page::new(Handlers {
        paint: Paint::new(to(), tab),
        life: Life::new(to(), tab),
        show: Show::new(to(), tab),
        load: Load::new(to(), tab),
        request: Request::new(to(), tab),
        dialogs: Dialogs::new(to(), tab),
        downloads: Downloads::new(to()),
        menus: Menus::new(to(), tab),
        finds: Finds::new(to(), tab),
        files: Files::new(to(), tab),
    })
}

/// What the pointer looks like for Chromium's `kind`.
fn pointer(kind: CursorType) -> Pointer {
    match kind {
        CursorType::HAND => Pointer::Hand,
        CursorType::IBEAM | CursorType::VERTICALTEXT => Pointer::Text,
        CursorType::WAIT | CursorType::PROGRESS => Pointer::Wait,
        CursorType::NOTALLOWED | CursorType::NODROP => Pointer::Forbidden,
        CursorType::GRAB => Pointer::Grab,
        CursorType::GRABBING | CursorType::MOVE => Pointer::Grabbing,
        CursorType::CROSS => Pointer::Cross,
        CursorType::COLUMNRESIZE
        | CursorType::EASTWESTRESIZE
        | CursorType::EASTRESIZE
        | CursorType::WESTRESIZE => Pointer::Columns,
        CursorType::ROWRESIZE
        | CursorType::NORTHSOUTHRESIZE
        | CursorType::NORTHRESIZE
        | CursorType::SOUTHRESIZE => Pointer::Rows,
        CursorType::NONE => Pointer::Hidden,
        _ => Pointer::Arrow,
    }
}

/// Where in `folder` a download called `name` goes: the name's last part
/// only, with a number when there is one already.
fn free(folder: &Path, name: &str) -> PathBuf {
    let name = Path::new(name)
        .file_name()
        .map_or_else(|| "download".into(), std::ffi::OsStr::to_os_string);
    let name = Path::new(&name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let end = name
        .extension()
        .map(|end| format!(".{}", end.to_string_lossy()))
        .unwrap_or_default();
    std::iter::once(folder.join(name))
        .chain((1..1000).map(|n| folder.join(format!("{stem} ({n}){end}"))))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(name))
}

/// Lends what `info` says was drawn of `tab` to the window.
#[cfg(not(target_os = "macos"))]
fn paint(browsing: &Browsing, tab: Tab, kind: PaintElementType, info: &AcceleratedPaintInfo) {
    let size = |n: i32| u32::try_from(n).unwrap_or(0);
    let plane = &info.planes[0];
    if info.plane_count != 1 || plane.fd < 0 {
        browsing.tell(&Tell::NoGpu);
        return;
    }
    let frame = Frame {
        number: 0,
        tab,
        list: (kind == PaintElementType::POPUP).then(|| browsing.list(tab)),
        width: size(info.extra.coded_size.width),
        height: size(info.extra.coded_size.height),
        visible: (
            size(info.extra.visible_rect.width),
            size(info.extra.visible_rect.height),
        ),
        stride: plane.stride,
        offset: plane.offset,
        modifier: info.modifier,
        bgra: info.format == ColorType::BGRA_8888,
    };
    #[expect(
        unsafe_code,
        reason = "the browser hands the descriptor over as a number"
    )]
    // SAFETY: The browser keeps the descriptor open until its callback
    // returns, and `lend` doesn't keep it.
    let buffer = unsafe { BorrowedFd::borrow_raw(plane.fd) };
    browsing.lend(frame, buffer);
}

/// Lends what `info` says was drawn of `tab` to the window.
#[cfg(target_os = "macos")]
fn paint(browsing: &Browsing, tab: Tab, kind: PaintElementType, info: &AcceleratedPaintInfo) {
    let size = |n: i32| u32::try_from(n).unwrap_or(0);
    #[expect(
        unsafe_code,
        reason = "the browser hands the surface over as a pointer"
    )]
    // SAFETY: The browser keeps the surface until its callback returns, and
    // `lend` doesn't keep it.
    let surface = unsafe {
        info.shared_texture_io_surface
            .cast::<objc2_io_surface::IOSurfaceRef>()
            .as_ref()
    };
    let Some(surface) = surface else {
        browsing.tell(&Tell::NoGpu);
        return;
    };
    let frame = Frame {
        number: 0,
        tab,
        list: (kind == PaintElementType::POPUP).then(|| browsing.list(tab)),
        width: size(info.extra.coded_size.width),
        height: size(info.extra.coded_size.height),
        visible: (
            size(info.extra.visible_rect.width),
            size(info.extra.visible_rect.height),
        ),
        // The surface knows how it's laid out.
        stride: 0,
        offset: 0,
        modifier: 0,
        bgra: info.format == ColorType::BGRA_8888,
    };
    browsing.lend(frame, surface);
}

wrap_render_handler! {
    struct Paint { browsing: Arc<Browsing>, tab: Tab }
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let (width, height) = self.browsing.pixels();
                *rect = Rect { x: 0, y: 0, width, height };
            }
        }
        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: c_int) {
            self.browsing.tell(&Tell::Listing(show != 0));
        }
        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(rect) = rect {
                self.browsing.put_list(self.tab, (rect.x, rect.y));
            }
        }
        fn on_accelerated_paint(&self, _browser: Option<&mut Browser>, kind: PaintElementType,
            _dirty: Option<&[Rect]>, info: Option<&AcceleratedPaintInfo>) {
            if let Some(info) = info { paint(&self.browsing, self.tab, kind, info); }
        }
        fn on_paint(&self, _browser: Option<&mut Browser>, _kind: PaintElementType,
            _dirty: Option<&[Rect]>, _buffer: *const u8, _width: c_int, _height: c_int) {
            self.browsing.tell(&Tell::NoGpu);
        }
        fn on_ime_composition_range_changed(&self, _browser: Option<&mut Browser>,
            _selected: Option<&Range>, letters: Option<&[Rect]>) {
            if let Some(first) = letters.and_then(<[Rect]>::first)
                && self.browsing.is_shown(self.tab) {
                self.browsing.tell(&Tell::Caret { x: first.x, y: first.y, height: first.height });
            }
        }
        fn on_text_selection_changed(&self, _browser: Option<&mut Browser>,
            text: Option<&CefString>, _range: Option<&Range>) {
            let text = text.map(ToString::to_string).unwrap_or_default();
            self.browsing.selected(self.tab, &text);
        }
    }
}

wrap_life_span_handler! {
    struct Life { browsing: Arc<Browsing>, tab: Tab }
    impl LifeSpanHandler {
        fn on_before_popup(&self, _browser: Option<&mut Browser>, _frame: Option<&mut cef::Frame>,
            _id: c_int, _address: Option<&CefString>, _name: Option<&CefString>,
            _place: WindowOpenDisposition, gesture: c_int, _features: Option<&PopupFeatures>,
            window: Option<&mut WindowInfo>, client: Option<&mut Option<Client>>,
            settings: Option<&mut BrowserSettings>, _extra: Option<&mut Option<DictionaryValue>>,
            _script: Option<&mut c_int>) -> c_int {
            let (Some(window), Some(client), Some(settings)) = (window, client, settings) else {
                return 1;
            };
            // Only a click opens another tab; a page can't by itself.
            if gesture == 0 { return 1; }
            *window = windowless();
            *settings = behaviour();
            *client = Some(self::client(&self.browsing, self.browsing.reserve(self.tab)));
            0
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser { self.browsing.created(self.tab, browser); }
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) { self.browsing.closed(self.tab); }
    }
}

wrap_display_handler! {
    struct Show { browsing: Arc<Browsing>, tab: Tab }
    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            address: Option<&CefString>) {
            if let (Some(frame), Some(address)) = (frame, address) && frame.is_main() != 0 {
                self.browsing.page(self.tab, |page| page.address = short(&address.to_string()));
            }
        }
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title {
                self.browsing.page(self.tab, |page| page.title = short(&title.to_string()));
            }
        }
        fn on_cursor_change(&self, _browser: Option<&mut Browser>, _cursor: Cursor,
            kind: CursorType, _custom: Option<&CursorInfo>) -> c_int {
            if self.browsing.is_shown(self.tab) { self.browsing.tell(&Tell::Pointer(pointer(kind))); }
            1
        }
    }
}

wrap_load_handler! {
    struct Load { browsing: Arc<Browsing>, tab: Tab }
    impl LoadHandler {
        fn on_loading_state_change(&self, _browser: Option<&mut Browser>, loading: c_int,
            back: c_int, forward: c_int) {
            self.browsing.page(self.tab, |page| {
                page.loading = loading != 0;
                page.back = back != 0;
                page.forward = forward != 0;
            });
        }
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            _how: TransitionType) {
            if let (Some(browser), Some(frame)) = (browser, frame) && frame.is_main() != 0 {
                self.browsing.zoom(self.tab, browser);
                self.browsing.page(self.tab, |page| page.failed = None);
            }
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            _status: c_int) {
            // Cookies wait half a minute in memory, and a browser that is
            // killed would lose the sign-in that was just made.
            if frame.is_some_and(|frame| frame.is_main() != 0)
                && let Some(cookies) = cookie_manager_get_global_manager(None) {
                cookies.flush_store(None);
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>,
            error: Errorcode, text: Option<&CefString>, address: Option<&CefString>) {
            let error = error.get_raw();
            if error == ABORTED || frame.is_none_or(|frame| frame.is_main() == 0) { return; }
            let text = text.map(ToString::to_string).filter(|text| !text.is_empty())
                .unwrap_or_else(|| format!("error {error}"));
            let address = address.map(ToString::to_string);
            self.browsing.page(self.tab, |page| {
                if let Some(address) = address { page.address = short(&address); }
                page.failed = Some(text);
            });
        }
    }
}

wrap_request_handler! {
    struct Request { browsing: Arc<Browsing>, tab: Tab }
    impl RequestHandler {
        fn on_open_urlfrom_tab(&self, _browser: Option<&mut Browser>, _frame: Option<&mut cef::Frame>,
            address: Option<&CefString>, place: WindowOpenDisposition, gesture: c_int) -> c_int {
            // A link opened with the wheel's button, or with Control.
            if ![
                WindowOpenDisposition::NEW_FOREGROUND_TAB,
                WindowOpenDisposition::NEW_BACKGROUND_TAB,
                WindowOpenDisposition::NEW_WINDOW,
            ].contains(&place) {
                return 0;
            }
            if let Some(address) = address && gesture != 0 {
                let ask = Ask::Open(self.browsing.reserve(self.tab), short(&address.to_string()));
                let mut task = Asked::new(Arc::clone(&self.browsing), ask, String::new());
                post_task(ThreadId::UI, Some(&mut task));
            }
            1
        }
        fn on_render_process_terminated(&self, _browser: Option<&mut Browser>,
            _status: TerminationStatus, _code: c_int, _text: Option<&CefString>) {
            self.browsing.page(self.tab, |page| {
                page.loading = false;
                page.failed = Some("The page crashed".to_owned());
            });
        }
    }
}

wrap_jsdialog_handler! {
    struct Dialogs { browsing: Arc<Browsing>, tab: Tab }
    impl JsdialogHandler {
        fn on_jsdialog(&self, _browser: Option<&mut Browser>, _origin: Option<&CefString>,
            kind: JsdialogType, text: Option<&CefString>, default: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>, _suppress: Option<&mut c_int>) -> c_int {
            let kind = match kind {
                JsdialogType::CONFIRM => Question::Confirm,
                JsdialogType::PROMPT => Question::Prompt,
                _ => Question::Alert,
            };
            let said = |text: Option<&CefString>| short(&text.map(ToString::to_string).unwrap_or_default());
            self.browsing.asking(self.tab, callback.map(|callback| callback.clone()), said(text));
            self.browsing.tell(&Tell::Question { tab: self.tab, kind, text: said(text), default: said(default) });
            1
        }
        fn on_before_unload_dialog(&self, _browser: Option<&mut Browser>, _text: Option<&CefString>,
            _reload: c_int, callback: Option<&mut JsdialogCallback>) -> c_int {
            self.browsing.asking(self.tab, callback.map(|callback| callback.clone()),
                "Leave this page? What was changed on it may not be saved.".to_owned());
            self.browsing.tell(&Tell::Question {
                tab: self.tab, kind: Question::Leave, text: String::new(), default: String::new(),
            });
            1
        }
        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            self.browsing.asking(self.tab, None, String::new());
        }
    }
}

wrap_download_handler! {
    struct Downloads { browsing: Arc<Browsing> }
    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _address: Option<&CefString>,
            _method: Option<&CefString>) -> c_int { 1 }
        fn on_before_download(&self, _browser: Option<&mut Browser>, _item: Option<&mut DownloadItem>,
            name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> c_int {
            let folder = self.browsing.downloads();
            let name = name.map(ToString::to_string).unwrap_or_default();
            if let Some(callback) = callback && std::fs::create_dir_all(folder).is_ok()
                && let Some(path) = free(folder, &name).to_str() {
                callback.cont(Some(&CefString::from(path)), 0);
            }
            1
        }
        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>,
            _callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return; };
            let path = CefString::from(&item.full_path()).to_string();
            if path.is_empty() { return; }
            let done = if item.is_complete() != 0 { Some(true) }
                else if item.is_canceled() != 0 || item.is_interrupted() != 0 { Some(false) }
                else { None };
            self.browsing.tell(&Tell::Download(Download {
                id: item.id(), path: short(&path), percent: u8::try_from(item.percent_complete()).ok(), done,
            }));
        }
    }
}

wrap_context_menu_handler! {
    struct Menus { browsing: Arc<Browsing>, tab: Tab }
    impl ContextMenuHandler {
        fn on_before_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut cef::Frame>,
            params: Option<&mut ContextMenuParams>, model: Option<&mut MenuModel>) {
            // Chromium's own menu would open in a window of its own: the
            // window shows one instead.
            if let Some(model) = model { model.clear(); }
            let Some(params) = params else { return; };
            if !self.browsing.is_shown(self.tab) { return; }
            let text = |text: &CefStringUserfree| short(&CefString::from(text).to_string());
            let can = |flag| *params.edit_state_flags().as_ref() & flag == flag;
            self.browsing.tell(&Tell::Menu(Menu {
                tab: self.tab,
                link: text(&params.link_url()),
                image: if params.media_type() == ContextMenuMediaType::IMAGE {
                    text(&params.source_url())
                } else {
                    String::new()
                },
                editable: params.is_editable() != 0,
                undo: can(sys::cef_context_menu_edit_state_flags_t::CM_EDITFLAG_CAN_UNDO),
                redo: can(sys::cef_context_menu_edit_state_flags_t::CM_EDITFLAG_CAN_REDO),
            }));
        }
    }
}

wrap_find_handler! {
    struct Finds { browsing: Arc<Browsing>, tab: Tab }
    impl FindHandler {
        fn on_find_result(&self, _browser: Option<&mut Browser>, _id: c_int, count: c_int,
            _place: Option<&Rect>, at: c_int, _over: c_int) {
            self.browsing.tell(&Tell::Found { tab: self.tab, count, at });
        }
    }
}

wrap_dialog_handler! {
    struct Files { browsing: Arc<Browsing>, tab: Tab }
    impl DialogHandler {
        fn on_file_dialog(&self, _browser: Option<&mut Browser>, mode: FileDialogMode,
            _title: Option<&CefString>, _path: Option<&CefString>,
            filters: Option<&mut CefStringList>, endings: Option<&mut CefStringList>,
            _names: Option<&mut CefStringList>, callback: Option<&mut FileDialogCallback>) -> c_int {
            let Some(callback) = callback else { return 0; };
            let what = match mode {
                FileDialogMode::OPEN => Choice::File,
                FileDialogMode::OPEN_MULTIPLE => Choice::Files,
                FileDialogMode::OPEN_FOLDER => Choice::Folder,
                // A page that wants to write files itself doesn't get to.
                _ => { callback.cancel(); return 1; }
            };
            // Files are the person's to choose: an agent's click gets none.
            if self.browsing.desk.acts(self.tab) {
                callback.cancel();
                return 1;
            }
            // (Taken, as a clone of a list that's the browser's is empty.)
            let list = |all: Option<&mut CefStringList>| -> Vec<String> {
                all.map(|all| std::mem::take(all).into_iter().collect()).unwrap_or_default()
            };
            let (filters, known) = (list(filters), list(endings));
            // Asked first before the endings of kinds such as image/* are
            // known, then again with a place for each.
            if known.len() < filters.len() { return 0; }
            let mut endings = Vec::new();
            for (filter, known) in filters.iter().zip(&known) {
                let known = if filter.starts_with('.') { filter } else { known };
                let before = endings.len();
                endings.extend(known.split(';').filter(|e| e.len() > 1).map(str::to_owned));
                if endings.len() == before {
                    // A kind nobody knows the endings of: any file may do.
                    endings.clear();
                    break;
                }
            }
            endings.truncate(100);
            self.browsing.choosing(self.tab, callback.clone());
            self.browsing.tell(&Tell::Choose { tab: self.tab, what, endings });
            1
        }
    }
}

/// What answers for a tab.
#[derive(Clone)]
struct Handlers {
    paint: RenderHandler,
    life: LifeSpanHandler,
    show: DisplayHandler,
    load: LoadHandler,
    request: RequestHandler,
    dialogs: JsdialogHandler,
    downloads: DownloadHandler,
    menus: ContextMenuHandler,
    files: DialogHandler,
    finds: FindHandler,
}

wrap_client! {
    struct Page { to: Handlers }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> { Some(self.to.paint.clone()) }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.to.life.clone()) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(self.to.show.clone()) }
        fn load_handler(&self) -> Option<LoadHandler> { Some(self.to.load.clone()) }
        fn request_handler(&self) -> Option<RequestHandler> { Some(self.to.request.clone()) }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> { Some(self.to.dialogs.clone()) }
        fn download_handler(&self) -> Option<DownloadHandler> { Some(self.to.downloads.clone()) }
        fn dialog_handler(&self) -> Option<DialogHandler> { Some(self.to.files.clone()) }
        fn find_handler(&self) -> Option<FindHandler> { Some(self.to.finds.clone()) }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> { Some(self.to.menus.clone()) }
    }
}

wrap_task! {
    pub(crate) struct Asked { browsing: Arc<Browsing>, ask: Ask, text: String }
    impl Task {
        fn execute(&self) { self.browsing.act(&self.ask, &self.text); }
    }
}
