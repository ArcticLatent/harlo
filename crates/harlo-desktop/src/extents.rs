//! Where a control is inside its window, as accessibility tells it.
//!
//! On Wayland an app doesn't know where its window is, so only a control's
//! place in the window means anything. The compositor says where the window
//! is, and the two together where on the desktop the control is.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use xa11y::{ElementData, Point, Rect};

/// How long an app has to say where one of its controls is.
const ANSWER: Duration = Duration::from_secs(2);

/// The kind of place asked for: from the window's corner.
const IN_WINDOW: u32 = 1;

/// How much the app and the compositor may differ on a window's size, in
/// pixels: one rounds where the other doesn't.
const SLACK: u32 = 2;

/// A control or window by its name on the accessibility bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    bus: String,
    path: String,
}

impl Address {
    /// The address of the control `data` was read from.
    pub(crate) fn of(data: &ElementData) -> Option<Self> {
        let part = |name: &str| Some(data.raw.get(name)?.as_str()?.to_owned());
        Some(Self {
            bus: part("bus_name")?,
            path: part("object_path")?,
        })
    }
}

/// Where each of `addresses` is in its window; `None` for one that doesn't
/// say.
pub(crate) fn in_window(addresses: &[Address]) -> Result<Vec<Option<Rect>>, String> {
    let ask = async || -> zbus::Result<Vec<Option<Rect>>> {
        let session = zbus::connection::Builder::session()
            .method_timeout(ANSWER)
            .build()
            .await?;
        let launcher =
            zbus::Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus").await?;
        let address: String = launcher.call("GetAddress", &()).await?;
        let bus = zbus::connection::Builder::address(address.as_str())
            .method_timeout(ANSWER)
            .build()
            .await?;
        let mut places = Vec::with_capacity(addresses.len());
        for Address { bus: name, path } in addresses {
            let component = zbus::Proxy::new(
                &bus,
                name.as_str(),
                path.as_str(),
                "org.a11y.atspi.Component",
            )
            .await?;
            let place: zbus::Result<(i32, i32, i32, i32)> =
                component.call("GetExtents", &(IN_WINDOW,)).await;
            places.push(place.ok().and_then(|(x, y, width, height)| {
                Some(Rect {
                    x,
                    y,
                    width: u32::try_from(width).ok().filter(|&width| width > 0)?,
                    height: u32::try_from(height).ok().filter(|&height| height > 0)?,
                })
            }));
        }
        Ok(places)
    };
    zbus::block_on(ask())
        .map_err(|error| format!("The app doesn't say where that control is: {error}"))
}

/// Where on the desktop the middle of `control` is, for a window whose
/// contents the compositor shows at `place`.
///
/// `frame` and `parts` are the window and what is directly in it, as the app
/// tells of them. When nothing in them has the size the compositor shows,
/// nothing says where the control is and there is no answer. A `scaled`
/// window is one the compositor stretches, as it may an X11 app's.
pub(crate) fn middle(
    control: Rect,
    frame: Rect,
    parts: &[Rect],
    place: Rect,
    scaled: bool,
) -> Option<Point> {
    let same = window_size(frame, place);
    let window = if same || (scaled && alike(frame, place)) {
        frame
    } else {
        without_shadow(frame, parts, place)?
    };
    let along = |start: i32, length: u32, from: i32, had: u32, to: i32, has: u32| {
        let middle = i64::from(start) + i64::from(length / 2) - i64::from(from);
        let inside = middle.checked_mul(i64::from(has))? / i64::from(had.max(1));
        i32::try_from(i64::from(to) + inside).ok()
    };
    Some(Point::new(
        along(
            control.x,
            control.width,
            window.x,
            window.width,
            place.x,
            place.width,
        )?,
        along(
            control.y,
            control.height,
            window.y,
            window.height,
            place.y,
            place.height,
        )?,
    ))
}

/// Whether `window` is as large as the compositor shows it, at `place`.
fn window_size(window: Rect, place: Rect) -> bool {
    window.width.abs_diff(place.width) <= SLACK && window.height.abs_diff(place.height) <= SLACK
}

/// The window shown at `place` inside `frame`, which counts the shadow the
/// app draws around it as part of it; the compositor doesn't.
///
/// The window starts where the first of its `parts` does, the title bar,
/// which is as wide as the window. What is below may leave a margin.
fn without_shadow(frame: Rect, parts: &[Rect], place: Rect) -> Option<Rect> {
    let contents = parts.iter().copied().reduce(union)?;
    let window = Rect {
        width: place.width,
        height: place.height,
        ..contents
    };
    (contents.width.abs_diff(place.width) <= SLACK && union(frame, window) == frame)
        .then_some(window)
}

/// Whether `a` and `b` have the same shape, whatever their size.
fn alike(a: Rect, b: Rect) -> bool {
    let across = f64::from(a.width) * f64::from(b.height);
    let down = f64::from(b.width) * f64::from(a.height);
    // (A hundredth: what rounding a small window's sides makes of it.)
    (across - down).abs() <= across.max(down) / 100.0
}

/// The smallest rectangle around `a` and `b`.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let far = |start: i32, length: u32| start.saturating_add_unsigned(length);
    Rect {
        x,
        y,
        width: far(a.x, a.width).max(far(b.x, b.width)).abs_diff(x),
        height: far(a.y, a.height).max(far(b.y, b.height)).abs_diff(y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_control_is_where_its_window_is_shown() {
        let window = rect(0, 0, 480, 360);
        let button = rect(100, 200, 80, 40);
        let place = rect(1000, 50, 480, 360);
        assert_eq!(
            middle(button, window, &[], place, false),
            Some(Point::new(1140, 270))
        );
        // A pixel of rounding is no other window.
        assert!(middle(button, window, &[], rect(1000, 50, 479, 361), false).is_some());
    }

    #[test]
    fn a_shadow_the_app_draws_is_not_part_of_the_window() {
        // A title bar and, with a margin around it, what is below.
        let window = rect(0, 0, 460, 740);
        let parts = [rect(20, 20, 420, 47), rect(32, 79, 396, 629)];
        let button = rect(32, 121, 396, 34);
        let place = rect(430, 10, 420, 700);
        assert_eq!(
            middle(button, window, &parts, place, false),
            Some(Point::new(640, 128))
        );
        // Without its parts nothing tells where it starts,
        assert_eq!(middle(button, window, &[], place, false), None);
        // nor does what is below when the title bar isn't told of: the window
        // would reach out of the shadow.
        let below = [rect(20, 67, 420, 653)];
        assert_eq!(middle(button, window, &below, place, false), None);
    }

    #[test]
    fn a_window_of_another_size_only_counts_when_stretched() {
        let window = rect(0, 0, 960, 720);
        let button = rect(200, 400, 160, 80);
        let place = rect(1000, 50, 480, 360);
        assert_eq!(middle(button, window, &[], place, false), None);
        assert_eq!(
            middle(button, window, &[], place, true),
            Some(Point::new(1140, 270))
        );
        assert_eq!(
            middle(button, window, &[], rect(0, 0, 480, 480), true),
            None
        );
    }
}
