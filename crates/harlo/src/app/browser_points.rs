//! Pointing at things on the page in the browser's panel: each gets a
//! number and the person's words, and goes along with the next message.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use base64::Engine as _;
use harlo_browser::wire::{Ask, Picked, Place, Tab};
use harlo_core::composer::PagePoint;
use harlo_core::server::Picture;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

use super::browser::{Browser, BrowserEvent};
use super::{App, Message};
use crate::task::{Effect, Task};

/// The most things one message points at: each may bring a picture, and
/// models take only so many.
const MOST: usize = 20;

/// The most characters said of one thing. Longer texts belong in the
/// message itself.
const WORDS: usize = 2000;

/// How much of the page a picture shows around the thing, in pixels, so it
/// can be told where the thing is.
const AROUND: u32 = 160;

/// The longest side of a picture, in pixels: models shrink larger ones.
const SIDE: u32 = 1024;

/// How thick the line around the thing is in its picture, in pixels.
const LINE: u32 = 3;

/// The line's colour, one that pages seldom have.
const RED: Rgb<u8> = Rgb([229, 35, 90]);

/// Something done while pointing at a page.
#[derive(Debug, Clone, PartialEq)]
pub enum PointEvent {
    /// Start pointing, or stop.
    Toggle,
    /// Take what's at a place of the view, in logical pixels.
    Pick(Place),
    /// Open the words of the thing with this number.
    Edit(u64),
    /// What's typed of the thing whose box is open.
    Says(String),
    /// Put it in the message.
    Keep,
    /// Close the box, and leave the message as it was.
    Cancel,
    /// Take it out of the message.
    Remove,
    /// The picture of the thing with this number is ready, or can't be had.
    Pictured(u64, Option<Picture>),
}

/// The thing whose box is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noting {
    /// The thing, with what's typed so far.
    pub point: PagePoint,
    /// The tab it's in.
    pub tab: Tab,
    /// Where it was when the box opened, in pixels.
    pub place: Place,
    /// Whether it isn't in the message yet.
    pub new: bool,
}

/// How pointing at pages goes.
#[derive(Debug, Default)]
pub struct Pointing {
    /// Whether the pointer points instead of using the page.
    pub on: bool,
    /// What's under the pointer, and where, in pixels.
    pub under: Option<(String, Place)>,
    /// Where the things pointed at are on the page shown, in pixels.
    pub places: Vec<(u64, Place)>,
    /// The thing whose box is open.
    pub noting: Option<Noting>,
    /// Why the last thing couldn't be taken.
    pub problem: Option<String>,
    /// The tabs the things are in.
    tabs: HashMap<u64, Tab>,
    /// Where the pointer is, in logical pixels.
    over: Option<(i32, i32)>,
    /// The thing the browser takes down now, and its tab.
    picking: Option<(u64, Tab)>,
    /// Counts the things.
    count: u64,
    /// What the browser looks after: a tab, and the things in it.
    watched: Option<(Tab, Vec<u64>)>,
}

impl Pointing {
    /// The browser ended, and what it knew of its pages with it.
    pub(super) fn end(&mut self) {
        *self = Self {
            noting: self.noting.take(),
            count: self.count,
            ..Self::default()
        };
    }

    /// Takes where things are now.
    pub(super) fn told(
        &mut self,
        tab: Tab,
        under: Option<(String, Place)>,
        places: Vec<(u64, Place)>,
    ) {
        if self.watched.as_ref().is_some_and(|(at, _)| *at == tab) {
            self.under = under.filter(|_| self.on);
            self.places = places;
        }
    }
}

impl Browser {
    /// Says where the pointer is over the page, while it points.
    pub fn point_over(&mut self, over: Option<(i32, i32)>) {
        if self.pointing.on && self.pointing.over != over {
            self.pointing.over = over;
            self.ask_point();
        }
    }

    fn ask_point(&self) {
        if let Some((tab, marks)) = &self.pointing.watched {
            self.ask(&Ask::Point {
                tab: *tab,
                over: self.pointing.over,
                marks: marks.clone(),
            });
        }
    }

    /// Has the browser look after the things `points` in the page shown.
    fn watch_points(&mut self, points: &[PagePoint]) {
        let page = self.page_seen();
        let pointing = &mut self.pointing;
        pointing.on &= page.is_some();
        if !pointing.on {
            pointing.over = None;
            pointing.under = None;
            pointing.problem = None;
        }
        let open = pointing.noting.as_ref().map(|noting| noting.point.id);
        let wanted = page
            .map(|tab| {
                let marks: Vec<u64> = (points.iter().map(|point| point.id))
                    .chain(open)
                    .filter(|id| pointing.tabs.get(id) == Some(&tab))
                    .collect();
                (tab, marks)
            })
            .filter(|(_, marks)| pointing.on || !marks.is_empty());
        if wanted == pointing.watched {
            return;
        }
        let before = std::mem::replace(&mut pointing.watched, wanted);
        let now = pointing.watched.as_ref().map(|(tab, _)| *tab);
        if let Some((tab, _)) = before.filter(|(tab, _)| now != Some(*tab)) {
            pointing.under = None;
            pointing.places.clear();
            self.ask(&Ask::EndPoint(tab));
        }
        self.ask_point();
    }
}

impl App {
    /// Handles something done while pointing at a page.
    pub(super) fn point_event(&mut self, event: PointEvent) -> Task<Message> {
        let page = Task::effect(Effect::Focus(crate::ids::BROWSER_PAGE));
        match event {
            PointEvent::Toggle => {
                self.settle_point();
                let seen = self.browser.page_seen().is_some();
                let pointing = &mut self.browser.pointing;
                pointing.on = !pointing.on && seen;
                return page;
            }
            PointEvent::Pick(place) => {
                self.settle_point();
                let Some(tab) = self.browser.page_seen() else {
                    return Task::none();
                };
                let pointing = &mut self.browser.pointing;
                if self.draft.points.len() >= MOST {
                    pointing.problem = Some(format!("A message takes up to {MOST} page notes."));
                    return Task::none();
                }
                pointing.problem = None;
                pointing.count += 1;
                let id = pointing.count;
                pointing.picking = Some((id, tab));
                self.browser.ask(&Ask::Pick { tab, id, place });
            }
            PointEvent::Edit(id) => {
                self.settle_point();
                let pointing = &mut self.browser.pointing;
                let point = self.draft.points.iter().find(|point| point.id == id);
                let place = pointing.places.iter().find(|(at, _)| *at == id);
                if let (Some(point), Some((_, place)), Some(tab)) =
                    (point, place, pointing.tabs.get(&id))
                {
                    pointing.noting = Some(Noting {
                        point: point.clone(),
                        tab: *tab,
                        place: *place,
                        new: false,
                    });
                }
            }
            PointEvent::Says(says) => {
                if let Some(noting) = &mut self.browser.pointing.noting {
                    noting.point.says = says;
                }
            }
            PointEvent::Keep => {
                self.keep_point();
                return page;
            }
            PointEvent::Cancel => {
                self.browser.pointing.noting = None;
                return page;
            }
            PointEvent::Remove => {
                if let Some(noting) = self.browser.pointing.noting.take() {
                    self.draft.points.retain(|p| p.id != noting.point.id);
                }
                return page;
            }
            PointEvent::Pictured(id, picture) => {
                let open = self.browser.pointing.noting.as_mut().map(|n| &mut n.point);
                for point in open.into_iter().chain(&mut self.draft.points) {
                    if point.id == id {
                        point.picture.clone_from(&picture);
                    }
                }
            }
        }
        Task::none()
    }

    /// Opens the box for what the browser took down as number `id`.
    pub(super) fn picked(&mut self, id: u64, picked: Picked) -> Task<Message> {
        let seen = self.browser.page_seen();
        let pointing = &mut self.browser.pointing;
        let Some((_, tab)) = pointing.picking.take_if(|(at, _)| *at == id) else {
            return Task::none();
        };
        if !picked.why.is_empty() {
            pointing.problem = Some(picked.why);
            return Task::none();
        }
        if !pointing.on || seen != Some(tab) {
            return Task::none();
        }
        let place = picked.place;
        pointing.tabs.insert(id, tab);
        pointing.noting = Some(Noting {
            point: PagePoint {
                id,
                says: String::new(),
                what: picked.what,
                title: picked.title,
                address: picked.address,
                about: picked.about,
                picture: None,
            },
            tab,
            place,
            new: true,
        });
        let Some(view) = picked.view else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || picture(&view, place))
                    .await
                    .ok()
                    .flatten()
            },
            move |picture| Message::Browser(BrowserEvent::Point(PointEvent::Pictured(id, picture))),
        )
    }

    /// Puts the thing whose box is open in the message.
    fn keep_point(&mut self) {
        let Some(mut point) = (self.browser.pointing.noting.take()).map(|noting| noting.point)
        else {
            return;
        };
        if let Some((end, _)) = point.says.char_indices().nth(WORDS) {
            point.says.truncate(end);
        }
        let points = &mut self.draft.points;
        if let Some(before) = points.iter_mut().find(|before| before.id == point.id) {
            *before = point;
        } else {
            points.push(point);
        }
    }

    /// Closes the box, as the person went on to something else. What they
    /// typed isn't lost.
    fn settle_point(&mut self) {
        let typed = (self.browser.pointing.noting.as_ref())
            .is_some_and(|noting| !noting.point.says.trim().is_empty());
        if typed {
            self.keep_point();
        } else {
            self.browser.pointing.noting = None;
        }
    }

    /// Follows what the message points at, and the page shown.
    pub(super) fn follow_points(&mut self) {
        let seen = self.browser.page_seen();
        if (self.browser.pointing.noting.as_ref()).is_some_and(|noting| seen != Some(noting.tab)) {
            self.settle_point();
        }
        self.browser.watch_points(&self.draft.points);
    }
}

/// The picture of what's at `place` in `view`, a PNG in Base64.
fn picture(view: &str, place: Place) -> Option<Picture> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(view)
        .ok()?;
    let mut view = image::load_from_memory(&png).ok()?.into_rgb8();
    let (width, height) = view.dimensions();
    // Within the view: what's scrolled out of it isn't in the picture.
    let within = |at: i32, size: i32, all: u32| {
        u32::try_from(at.saturating_add(size)).map_or(0, |end| end.min(all))
    };
    let (left, right) = (
        within(place.x, 0, width),
        within(place.x, place.width, width),
    );
    let (top, bottom) = (
        within(place.y, 0, height),
        within(place.y, place.height, height),
    );
    if left >= right || top >= bottom {
        return None;
    }
    outline(&mut view, (left, top), (right, bottom));
    let (x, y) = (left.saturating_sub(AROUND), top.saturating_sub(AROUND));
    let cut = image::imageops::crop_imm(
        &view,
        x,
        y,
        (right + AROUND).min(width) - x,
        (bottom + AROUND).min(height) - y,
    )
    .to_image();
    let mut shown = DynamicImage::ImageRgb8(cut);
    if shown.width().max(shown.height()) > SIDE {
        shown = shown.resize(SIDE, SIDE, image::imageops::FilterType::Lanczos3);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    shown.write_to(&mut png, ImageFormat::Png).ok()?;
    Picture::new("page-note.png", "image/png", png.into_inner())
}

/// Draws a line around what's between two corners, outside it where there's
/// room.
fn outline(view: &mut RgbImage, (left, top): (u32, u32), (right, bottom): (u32, u32)) {
    let (width, height) = view.dimensions();
    let (x0, y0) = (left.saturating_sub(LINE), top.saturating_sub(LINE));
    let (x1, y1) = ((right + LINE).min(width), (bottom + LINE).min(height));
    let mut fill = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>| {
        for y in ys {
            for x in xs.clone() {
                view.put_pixel(x, y, RED);
            }
        }
    };
    fill(x0..x1, y0..(y0 + LINE).min(y1));
    fill(x0..x1, y1.saturating_sub(LINE)..y1);
    fill(x0..(x0 + LINE).min(x1), y0..y1);
    fill(x1.saturating_sub(LINE)..x1, y0..y1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white view in Base64.
    fn view(width: u32, height: u32) -> String {
        let white = RgbImage::from_pixel(width, height, Rgb([255, 255, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(white)
            .write_to(&mut png, ImageFormat::Png)
            .expect("a PNG");
        base64::engine::general_purpose::STANDARD.encode(png.into_inner())
    }

    fn at(x: i32, y: i32, width: i32, height: i32) -> Place {
        Place {
            x,
            y,
            width,
            height,
        }
    }

    fn shown(view: &str, place: Place) -> Option<RgbImage> {
        let picture = picture(view, place)?;
        Some(
            image::load_from_memory(&picture.data)
                .expect("a picture")
                .into_rgb8(),
        )
    }

    #[test]
    fn a_picture_shows_the_thing_outlined_with_some_of_the_page_around() {
        let view = view(1000, 800);
        let picture = shown(&view, at(400, 300, 100, 40)).expect("in sight");
        assert_eq!(picture.dimensions(), (100 + 320, 40 + 320));
        assert_eq!(*picture.get_pixel(159, 180), RED, "left of the thing");
        assert_eq!(*picture.get_pixel(200, 180), Rgb([255, 255, 255]));
        let corner = shown(&view, at(-20, -20, 60, 60)).expect("partly in sight");
        assert_eq!(corner.dimensions(), (40 + 160, 40 + 160));
    }

    #[test]
    fn a_large_thing_is_shrunk_and_one_out_of_sight_has_no_picture() {
        let view = view(3000, 1500);
        let whole = shown(&view, at(0, -500, 3000, 9000)).expect("in sight");
        assert_eq!(whole.dimensions(), (1024, 512));
        assert_eq!(shown(&view, at(10, 1600, 50, 50)), None);
        assert_eq!(shown(&view, at(-90, 10, 50, 50)), None);
    }
}
