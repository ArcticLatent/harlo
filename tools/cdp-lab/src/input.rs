// Rust guideline compliant 2026-10-09

use super::Lab;
use anyhow::Result;
use chromiumoxide::{
    Page,
    cdp::browser_protocol::input::{
        DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams,
        DispatchMouseEventType as Mouse, InsertTextParams, MouseButton,
    },
};
use slint::platform::Key;
use std::time::Instant;
use tokio::sync::mpsc::Sender;

#[derive(Debug)]
pub(super) enum Command {
    Tab(i32),
    Click(i32, i32, Instant),
    Wheel(i32, i32, f32, f32),
    Key(String),
    Target(i32, Instant),
    Marks(bool),
    Pause(bool),
    Collapse(bool),
    FullSpeed(bool),
}

pub(super) fn bind(ui: &Lab, tx: &Sender<Command>) {
    let sender = tx.clone();
    let send = move |command| {
        if sender.try_send(command).is_err() {
            eprintln!("Browser busy or closed; dropped input");
        }
    };
    ui.on_choose({
        let send = send.clone();
        move |i| send(Command::Tab(i))
    });
    ui.on_click({
        let send = send.clone();
        move |x, y| send(Command::Click(x, y, Instant::now()))
    });
    ui.on_wheel({
        let send = send.clone();
        move |x, y, dx, dy| send(Command::Wheel(x, y, dx, dy))
    });
    ui.on_key({
        let send = send.clone();
        move |key| send(Command::Key(key.to_string()))
    });
    ui.on_target({
        let send = send.clone();
        move |i| send(Command::Target(i, Instant::now()))
    });
    ui.on_marks({
        let send = send.clone();
        move |marked| send(Command::Marks(marked))
    });
    ui.on_collapse({
        let send = send.clone();
        move |hidden| send(Command::Collapse(hidden))
    });
    ui.on_speed({
        let send = send.clone();
        move |full| send(Command::FullSpeed(full))
    });
    ui.on_takeover(move |paused| send(Command::Pause(paused)));
}

pub(super) async fn click(page: &Page, x: f64, y: f64) -> Result<()> {
    for kind in [Mouse::MousePressed, Mouse::MouseReleased] {
        let mut event = DispatchMouseEventParams::new(kind, x, y);
        event.button = Some(MouseButton::Left);
        event.click_count = Some(1);
        page.execute(event).await?;
    }
    Ok(())
}

pub(super) async fn wheel(page: &Page, x: i32, y: i32, dx: f32, dy: f32) -> Result<()> {
    let mut event = DispatchMouseEventParams::new(Mouse::MouseWheel, x, y);
    event.delta_x = Some(dx.into());
    event.delta_y = Some(dy.into());
    page.execute(event).await?;
    Ok(())
}

pub(super) async fn key(page: &Page, text: &str) -> Result<()> {
    let special = [
        (Key::Backspace, "Backspace", 8),
        (Key::Tab, "Tab", 9),
        (Key::Return, "Enter", 13),
        (Key::LeftArrow, "ArrowLeft", 37),
        (Key::RightArrow, "ArrowRight", 39),
        (Key::Delete, "Delete", 46),
    ];
    if let Some((_, name, code)) = special
        .into_iter()
        .find(|(key, _, _)| text.starts_with(char::from(*key)))
    {
        for kind in [
            DispatchKeyEventType::RawKeyDown,
            DispatchKeyEventType::KeyUp,
        ] {
            let mut event = DispatchKeyEventParams::new(kind);
            event.key = Some(name.into());
            event.code = Some(name.into());
            event.windows_virtual_key_code = Some(code);
            page.execute(event).await?;
        }
    } else if !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c))
    {
        page.execute(InsertTextParams::new(text)).await?;
    }
    Ok(())
}
