//! Standalone Linux transcript integration probe. No Harlo services or user data.

// Rust guideline compliant 2026-10-09

mod host;

use gtk::prelude::*;
use gtk::{DrawingArea, gdk, glib};
use pulldown_cmark::{Event, Options, Parser, html};
use slint::ComponentHandle as _;
use std::error::Error;
use std::time::Duration;
use wry::{NewWindowResponse, PermissionResponse, WebViewBuilder, WebViewBuilderExtUnix as _};

slint::slint! { #[edition = "1.19"] export { Shell, Details } from "src/shell.slint"; }

const ANSWER: &str = include_str!("answer.md");

fn render(markdown: &str) -> String {
    let events = Parser::new_ext(
        markdown,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    )
    .map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        other => other,
    });
    let mut body = String::new();
    html::push_html(&mut body, events);
    let clean = ammonia::Builder::default()
        .rm_tags(&["a", "img"])
        .clean(&body);
    include_str!("document.html").replace("<!--answer-->", &clean.to_string())
}

fn fit(shell: &Shell, pane: &gtk::Box) {
    pane.set_margin_start(shell.get_left_inset());
    pane.set_margin_top(shell.get_top_inset());
    pane.set_margin_bottom(shell.get_bottom_inset());
}

fn dialog_actions(
    shell: &Shell,
    dialog: &Details,
    stage: &gtk::Overlay,
    card: &DrawingArea,
    chrome: &DrawingArea,
) {
    let content = stage.clone();
    let panel = card.clone();
    shell.on_show_dialog(move || {
        content.set_sensitive(false);
        panel.show();
        panel.grab_focus();
    });
    let content = stage.clone();
    let panel = card.clone();
    let owner = chrome.clone();
    dialog.on_dismiss(move || {
        panel.hide();
        content.set_sensitive(true);
        owner.grab_focus();
    });
    let weak = dialog.as_weak();
    card.connect_key_press_event(move |_, event| {
        if event.keyval() == gdk::keys::constants::Escape {
            if let Some(dialog) = weak.upgrade() {
                dialog.invoke_dismiss();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
}

fn mount(pane: &gtk::Box) -> Result<wry::WebView, wry::Error> {
    WebViewBuilder::new()
        .with_incognito(true)
        .with_javascript_disabled()
        .with_navigation_handler(|url| url == "about:blank")
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_html(render(ANSWER))
        .build_gtk(pane)
}

fn main() -> Result<(), Box<dyn Error>> {
    gtk::init()?;
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Harlo · Transcript lab");
    window.set_default_size(1120, 840);
    window.set_size_request(800, 540);
    window.connect_destroy(|_| gtk::main_quit());
    let root = gtk::Overlay::new();
    let stage = gtk::Overlay::new();
    let chrome = DrawingArea::new();
    let card = DrawingArea::new();
    let pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.add(&root);
    root.add(&stage);
    stage.add(&chrome);
    // An overlay doesn't impose the previous WebView size as a new minimum.
    stage.add_overlay(&pane);
    root.add_overlay(&card);
    card.set_size_request(396, 184);
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_no_show_all(true);

    host::install(chrome.clone(), card.clone())?;
    let shell = Shell::new()?;
    let dialog = Details::new()?;
    shell.show()?;
    dialog.show()?;
    dialog_actions(&shell, &dialog, &stage, &card, &chrome);
    let backend = window.display().type_().name();
    shell.set_backend(backend.into());
    fit(&shell, &pane);
    let weak = shell.as_weak();
    let slot = pane.clone();
    shell.on_resize_pane(move || {
        if let Some(shell) = weak.upgrade() {
            fit(&shell, &slot);
        }
    });
    let weak = shell.as_weak();
    shell.on_copy_markdown(move || {
        gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(ANSWER);
        if let Some(shell) = weak.upgrade() {
            shell.set_status("Copied the full answer as Markdown".into());
        }
    });
    // The empty shell provides a per-process memory baseline on the same display.
    let shell_only = std::env::args_os().any(|arg| arg == "--shell-only");
    let view = (!shell_only).then(|| mount(&pane)).transpose()?;
    let weak = shell.as_weak();
    window.connect_key_press_event(move |_, event| {
        if card.is_visible() || event.keyval() != gdk::keys::constants::F6 {
            return glib::Propagation::Proceed;
        }
        if chrome.is_focus()
            && let Some(view) = &view
        {
            if let Err(error) = view.focus() {
                eprintln!("WebView focus failed: {error}");
            }
        } else if let Some(shell) = weak.upgrade() {
            chrome.grab_focus();
            shell.invoke_compose();
        }
        glib::Propagation::Stop
    });
    // The prototype only needs Slint timers for the text caret, not a second frame loop.
    let timer = glib::timeout_add_local(Duration::from_millis(40), || {
        slint::platform::update_timers_and_animations();
        glib::ControlFlow::Continue
    });
    window.show_all();
    if shell_only {
        eprintln!("{backend} · shell only");
    } else {
        eprintln!("{backend} · WebKitGTK {}", wry::webview_version()?);
    }
    gtk::main();
    timer.remove();
    dialog.hide()?;
    shell.hide()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ANSWER, Shell, render};
    use slint::ComponentHandle as _;
    use slint::platform::{PointerEventButton, WindowEvent};

    #[test]
    fn shell_resizes_around_the_transcript_without_losing_the_draft() {
        i_slint_backend_testing::init_no_event_loop();
        let shell = Shell::new().expect("Slint shell");
        shell.show().expect("show shell");
        shell
            .window()
            .set_size(slint::LogicalSize::new(1120., 840.));
        let click = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            shell
                .window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            shell
                .window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            shell
                .window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        let left = shell.get_left_inset();
        let bottom = shell.get_bottom_inset();
        click(300., 762.);
        shell.window().dispatch_event(WindowEvent::KeyPressed {
            text: "Draft".into(),
        });
        click(265., 30.);
        assert_eq!(shell.get_left_inset(), 0);
        click(1050., 818.);
        assert!(shell.get_bottom_inset() > bottom);
        click(1050., 818.);
        click(60., 30.);
        assert_eq!(
            (shell.get_left_inset(), shell.get_bottom_inset()),
            (left, bottom)
        );
        assert_eq!(shell.get_draft(), "Draft");
    }

    #[test]
    fn one_document_contains_the_whole_answer_in_reading_order() {
        let document = render(ANSWER);
        let mut tail = document.as_str();
        for token in [
            "<h2>",
            "<strong>",
            "<ol>",
            "<pre><code>",
            "<table>",
            "Only the cache changes.",
        ] {
            tail = tail
                .split_once(token)
                .unwrap_or_else(|| panic!("missing {token}"))
                .1;
        }
    }

    #[test]
    fn raw_markup_and_markdown_links_cannot_load_content() {
        let document = render(
            "<script>run()</script>\n\n![pixel](https://invalid.example/) [click](javascript:run())\n\n<iframe src='file:///x'>",
        );
        for tag in ["<script", "<iframe", "<a ", "<img"] {
            assert!(!document.contains(tag), "unexpected {tag}");
        }
    }
}
