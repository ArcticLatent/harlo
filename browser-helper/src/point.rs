//! The person pointing at things on a page: what's under the pointer, what a
//! thing is, and where it is now.
//!
//! The window draws the outlines and the marks, so nothing is added to the
//! page. What was pointed at is remembered in a world apart from the page's
//! own scripts, which goes with the page.

// Rust guideline compliant 2026-10-09

use std::os::fd::AsFd as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use harlo_browser_read::plain_address;
use harlo_browser_wire::{Outcome, Picked, Place, Tab, Tell, attach, send};
use serde_json::{Value, json};

use crate::agent::{Hand, Step};
use crate::tabs::{Browsing, held};

/// How often the page is looked at while it's pointed at: often enough for
/// the marks to go along when it scrolls.
const AGAIN: Duration = Duration::from_millis(60);

/// How often once nothing has moved for [`STILL`], so a page with marks that
/// nobody touches takes little work.
const SELDOM: Duration = Duration::from_millis(200);

/// How long the page has to be still for that.
const STILL: Duration = Duration::from_secs(2);

/// What's looked after in a tab.
#[derive(Default)]
pub(crate) struct Watch {
    over: Option<(i32, i32)>,
    marks: Vec<u64>,
}

/// Where the thing at a place and those pointed at are, and what it is.
///
/// Names never hold what's in a field, which may be a secret.
const LOOK: &str = r"function (x, y, ids, pick, w, h) {
  const d = devicePixelRatio, kept = (globalThis.harloPoints ||= new Map());
  const short = (text, most) => {
    text = (text || '').trim().replace(/\s+/g, ' ');
    return text.length > most ? text.slice(0, most).trim() + '…' : text;
  };
  const place = r => ({ x: Math.round(r.left * d), y: Math.round(r.top * d),
    width: Math.round(r.width * d), height: Math.round(r.height * d) });
  const now = thing => {
    if (!thing.el) return place(new DOMRect(thing.x - scrollX, thing.y - scrollY, thing.w, thing.h));
    if (!thing.el.isConnected) return null;
    const r = thing.el.getBoundingClientRect();
    return r.width || r.height ? place(r) : null;
  };
  const at = (x, y) => {
    let el = document.elementFromPoint(x / d, y / d);
    while (el && el.shadowRoot) {
      const inner = el.shadowRoot.elementFromPoint(x / d, y / d);
      if (!inner || inner === el) break;
      el = inner;
    }
    return el && (el.closest('svg') || el);
  };
  const KINDS = { A: 'link', BUTTON: 'button', IMG: 'picture', svg: 'icon', VIDEO: 'video', CANVAS: 'drawing',
    SELECT: 'list', TEXTAREA: 'field', P: 'text', SPAN: 'text', LABEL: 'label', LI: 'list entry', TABLE: 'table',
    TD: 'cell', TH: 'cell', NAV: 'navigation', HEADER: 'header', FOOTER: 'footer', FORM: 'form', IFRAME: 'frame',
    DIALOG: 'dialog', BODY: 'page', HTML: 'page', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading',
    H5: 'heading', H6: 'heading' };
  const isField = el => /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable;
  const pushes = el => el.tagName === 'INPUT' && /^(button|submit|reset)$/.test(el.type);
  const what = el => {
    const role = el.getAttribute('role');
    const kind = pushes(el) || role === 'button' ? 'button'
      : el.tagName === 'INPUT' ? ({ checkbox: 'checkbox', radio: 'choice', range: 'slider' })[el.type] || 'field'
      : el.isContentEditable ? 'field' : KINDS[el.tagName] || 'box';
    const name = el.getAttribute('aria-label') || el.getAttribute('alt') || (pushes(el) ? el.value
      : isField(el) ? (el.labels && el.labels[0] && el.labels[0].innerText) || el.placeholder || el.name || ''
      : kind === 'page' ? document.title
      : el.querySelector('input, textarea, select, [contenteditable]') ? '' : el.innerText || '');
    return short(name, 60) ? `${kind} “${short(name, 60)}”` : kind;
  };
  if (!pick) {
    const el = x === null ? null : at(x, y);
    const marks = [];
    for (const id of ids) {
      const thing = kept.get(id), where = thing && now(thing);
      if (where) marks.push([id, where]);
    }
    return { under: el ? [what(el), place(el.getBoundingClientRect())] : null, marks };
  }
  const about = [];
  const say = (name, value) => value && about.push([name, String(value)]);
  let thing, name;
  if (w && h) {
    thing = { x: x / d + scrollX, y: y / d + scrollY, w: w / d, h: h / d };
    name = 'area';
    const inside = [];
    for (const el of document.querySelectorAll('h1,h2,h3,h4,h5,h6,p,a,button,input,select,textarea,img,label,li,td')) {
      const r = el.getBoundingClientRect(), cx = (r.left + r.width / 2) * d, cy = (r.top + r.height / 2) * d;
      if (r.width && r.height && cx >= x && cx <= x + w && cy >= y && cy <= y + h) inside.push(what(el));
      if (inside.length === 12) break;
    }
    say('Inside', inside.join(', '));
    say('Size', `${Math.round(w / d)} × ${Math.round(h / d)} px`);
  } else {
    const el = at(x, y);
    if (!el) return { why: 'Nothing is there.' };
    thing = { el };
    name = what(el);
    const tag = [el.tagName.toLowerCase()];
    for (const a of ['id', 'class', 'name', 'type', 'role', 'placeholder', 'data-testid'])
      if (el.getAttribute(a)) tag.push(`${a}=${JSON.stringify(short(el.getAttribute(a), 160))}`);
    say('Element', `<${tag.join(' ')}>`);
    const path = [];
    for (let up = el; up && up !== document.body && path.length < 7; up = up.parentElement || up.getRootNode().host) {
      let step = CSS.escape(up.localName);
      if (up.id) { path.unshift(`${step}#${CSS.escape(up.id)}`); break; }
      const same = up.parentElement ? [...up.parentElement.children].filter(c => c.localName === up.localName) : [];
      if (same.length > 1) step += `:nth-of-type(${same.indexOf(up) + 1})`;
      path.unshift(step);
    }
    say('Path', path.join(' > '));
    if (!isField(el) && !el.querySelector('input, textarea, select, [contenteditable]')) say('Text', short(el.innerText, 400));
    const s = getComputedStyle(el), r = el.getBoundingClientRect();
    say('Looks', `${Math.round(r.width)} × ${Math.round(r.height)} px, ${s.fontSize} ${short(s.fontFamily, 80)}, weight `
      + `${s.fontWeight}, ${s.color} on ${s.backgroundColor}`);
    const link = el.closest('a[href]');
    if (link) say('Leads to', link.href);
    if (el.currentSrc && !el.currentSrc.startsWith('data:')) say('Source', el.currentSrc);
  }
  kept.set(pick, thing);
  return { what: name, about, place: now(thing) };
}";

/// Looks after `marks` in `tab`, and what's at `over`, until
/// [`Desk::pointing`](crate::agent::Desk) has no such tab any more.
pub(crate) fn watch(browsing: &Arc<Browsing>, tab: Tab, over: Option<(i32, i32)>, marks: Vec<u64>) {
    let watch = Watch { over, marks };
    if held(&browsing.desk.pointing).insert(tab, watch).is_some() {
        return;
    }
    let hand = person(browsing, tab);
    std::thread::spawn(move || {
        let mut told = None;
        let mut moved = Instant::now();
        // Until it has come, the page has nobody to answer to.
        let mut listening = false;
        loop {
            // Looked at first and let go: the browser's own thread wants it
            // too, and the steps below wait for that thread.
            let wanted = held(&hand.browsing.desk.pointing)
                .get(&tab)
                .map(|watch| (watch.over, watch.marks.clone()));
            let Some((over, marks)) = wanted else {
                return;
            };
            listening = listening || hand.listen().is_ok();
            // A page that's loading or asks something has nothing to show.
            let seen = hand.look(over, &marks).unwrap_or_default();
            if told.as_ref() != Some(&seen) {
                let (under, marks) = seen.clone();
                hand.browsing.tell(&Tell::Pointing { tab, under, marks });
                told = Some(seen);
                moved = Instant::now();
            }
            let still = over.is_none() && moved.elapsed() > STILL;
            std::thread::sleep(if still { SELDOM } else { AGAIN });
        }
    });
}

/// Takes down what's at `place` of `tab` as number `id`, and tells the
/// window.
pub(crate) fn pick(browsing: &Arc<Browsing>, tab: Tab, id: u64, place: Place) {
    let hand = person(browsing, tab);
    std::thread::spawn(move || {
        let picked = hand.pick(id, place).unwrap_or_else(|outcome| Picked {
            why: match outcome {
                Outcome::Failed(why) => why,
                _ => "It couldn't be taken down.".to_owned(),
            },
            ..Picked::default()
        });
        let sent = serde_json::to_string(&picked)
            .map_err(std::io::Error::other)
            .and_then(|text| attach(&text))
            .and_then(|text| {
                send(
                    hand.browsing.socket(),
                    &Tell::Picked(id),
                    Some(text.as_fd()),
                )
            });
        if sent.is_err() {
            // Without its text the window knows that it failed.
            hand.browsing.tell(&Tell::Picked(id));
        }
    });
}

/// The person's hand on `tab`, for any site.
fn person(browsing: &Arc<Browsing>, tab: Tab) -> Hand {
    Hand {
        browsing: Arc::clone(browsing),
        tab,
        sites: None,
    }
}

/// What's under the pointer, and where the marks are.
type Seen = (Option<(String, Place)>, Vec<(u64, Place)>);

impl Hand {
    fn look(&self, over: Option<(i32, i32)>, marks: &[u64]) -> Step<Seen> {
        if over.is_none() && marks.is_empty() {
            return Ok(Seen::default());
        }
        let load = self.load()?;
        let (x, y) = over.unzip();
        let seen = self.run(&load, None, LOOK, &[json!(x), json!(y), json!(marks)])?;
        Ok((taken(&seen["under"]), taken(&seen["marks"])))
    }

    fn pick(&self, id: u64, at: Place) -> Step<Picked> {
        self.listen()?;
        let load = self.load()?;
        let arguments = [
            json!(at.x),
            json!(at.y),
            json!([]),
            json!(id),
            json!(at.width),
            json!(at.height),
        ];
        let given = self.run(&load, None, LOOK, &arguments)?;
        let mut about: Vec<(String, String)> = taken(&given["about"]);
        for (name, value) in &mut about {
            if name == "Leads to" || name == "Source" {
                *value = plain_address(value);
            }
        }
        // A view that shows a password or a code stays here.
        let view = if self.scan(&load)?.1 {
            None
        } else {
            let taken = self.step("Page.captureScreenshot", json!({ "format": "png" }))?;
            let same = self.load()? == load;
            taken["data"].as_str().filter(|_| same).map(str::to_owned)
        };
        let page = self.browsing.standing(self.tab).unwrap_or_default();
        Ok(Picked {
            why: String::new(),
            what: given["what"].as_str().unwrap_or_default().to_owned(),
            about,
            title: page.title,
            address: plain_address(&page.address),
            place: taken(&given["place"]),
            view,
        })
    }
}

/// What `value` holds, or nothing when the page gave something else.
fn taken<T: serde::de::DeserializeOwned + Default>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_default()
}
