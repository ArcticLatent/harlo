//! What agents do to a page: reading it, clicking, filling in its fields.
//!
//! Each act runs on a thread of its own, as a row of small steps that wait
//! for the browser. The steps are the ones here and no others: an agent
//! names what to do, and never sends the browser a command or a script. The
//! functions run in the page are constants, in a world apart from the
//! page's own scripts.
//!
//! Before each act the page's site is compared with those the person allowed
//! the agent, and again after reading, as a page can leave at any time.

// Rust guideline compliant 2026-10-09

#![expect(
    clippy::transmute_ptr_to_ptr,
    reason = "cef-rs 156 generates reference transmutes in wrap_* macros"
)]

use std::collections::{HashMap, HashSet};
use std::os::raw::c_int;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cef::{rc::Rc as _, *};
use harlo_browser_read::{fields, is_secret, outline, plain_address};
use harlo_browser_wire::{Act, Held, KEYS, Outcome, Spot, Tab, Tell, send_with};
use serde_json::{Value, json};

use crate::tabs::{Browsing, held, key};

/// How long one step may take. Pages answer in milliseconds; one that
/// hasn't by then is stuck in a script of its own.
const STEP: Duration = Duration::from_secs(10);

/// How long a page may load before an act goes on without the rest of it.
const LOADING: Duration = Duration::from_secs(15);

/// How long after a click a page is given to start on what it does.
const START: Duration = Duration::from_millis(200);

/// How often something waited for is looked at again.
const AGAIN: Duration = Duration::from_millis(50);

/// How often the page is read while it's waited for a text.
const LOOK: Duration = Duration::from_millis(400);

/// The most fields that are looked at for secrets one by one; what's past
/// them counts as one.
const FIELDS: usize = 200;

/// The most frames that are looked at for secrets. A page with more has no
/// picture taken of it.
const FRAMES: usize = 100;

/// What's said of a field only the person fills in.
const SECRET: &str = "That field is for a password, a sign-in code or a card number, which only the \
    person fills in. Ask them to do it in Harlo's browser panel, then go on.";

/// Where to click a thing: its middle, in the view's pixels, once it's in
/// sight and nothing else lies over it.
const PLACE: &str = r"function () {
  let el = this.nodeType === 1 ? this : this.parentElement;
  if (!el || !el.isConnected) return { why: 'It is no longer on the page. Read the page again.' };
  if (el.matches(':disabled')) return { why: 'It is disabled.' };
  if (el.tagName === 'SELECT') return { why: 'It is a list of choices: choose one with fill.' };
  const box = e => {
    e.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    return [...e.getClientRects()].find(r => r.width > 1 && r.height > 1);
  };
  let at = box(el);
  if (!at) for (const label of el.labels || []) if ((at = box(label))) { el = label; break; }
  if (!at) return { why: 'It is not visible.' };
  const middle = (from, to, most) => (Math.max(from, 0) + Math.min(to, most)) / 2;
  const x = middle(at.left, at.right, innerWidth), y = middle(at.top, at.bottom, innerHeight);
  const hit = el.getRootNode().elementFromPoint(x, y);
  if (!hit) return { why: 'It is out of sight.' };
  const of = hit.closest('label');
  if (!el.contains(hit) && !hit.contains(el) && !(of && of.control === el)) {
    const words = (hit.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 60);
    return { why: `Something covers it: ${hit.tagName.toLowerCase()} '${words}'.` };
  }
  if (/^(IFRAME|FRAME|OBJECT|EMBED)$/.test(hit.tagName)) return { why: 'Frames are out of reach.' };
  return { x: x * devicePixelRatio, y: y * devicePixelRatio };
}";

/// Whether a place on the picture can be clicked.
const REACH: &str = r"function (x, y) {
  const hit = document.elementFromPoint(x / devicePixelRatio, y / devicePixelRatio);
  if (!hit) return { why: 'That is outside the page.' };
  if (/^(IFRAME|FRAME|OBJECT|EMBED)$/.test(hit.tagName)) return { why: 'Frames are out of reach.' };
  return { x, y };
}";

/// Puts a list's choice or a date in, or makes a field ready to be typed in.
const FILL: &str = r"function (text) {
  const el = this.nodeType === 1 ? this : this.parentElement;
  if (!el || !el.isConnected) return { why: 'It is no longer on the page. Read the page again.' };
  if (el.matches(':disabled') || el.readOnly) return { why: 'It cannot be changed.' };
  const changed = () => {
    for (const what of ['input', 'change']) el.dispatchEvent(new Event(what, { bubbles: true }));
    return { done: true };
  };
  const plain = words => words.trim().replace(/\s+/g, ' ').toLowerCase();
  el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  if (el.tagName === 'SELECT') {
    const all = [...el.options];
    const one = all.find(o => plain(o.label) === plain(text)) || all.find(o => o.value === text);
    if (!one || one.disabled)
      return { why: 'It has no such choice. It has: ' + all.slice(0, 60).map(o => o.label).join(', ') };
    el.focus({ preventScroll: true });
    one.selected = true;
    return changed();
  }
  const type = el.tagName === 'INPUT' ? el.type : '';
  if (/^(checkbox|radio|button|submit|reset|image|file)$/.test(type)) return { why: 'Click it instead.' };
  if (/^(date|time|datetime-local|month|week|color|range)$/.test(type)) {
    const before = el.value;
    el.focus({ preventScroll: true });
    el.value = text;
    if (text && (!el.value || (type === 'color' && el.value !== text.toLowerCase()))) {
      el.value = before;
      return { why: `It is a ${type} field, which takes a value such as ` + ({ date: '2026-12-31',
        time: '18:30', 'datetime-local': '2026-12-31T18:30', month: '2026-12', week: '2026-W52',
        color: '#ff8800', range: '50' })[type] + '.' };
    }
    return changed();
  }
  if (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA' && !el.isContentEditable)
    return { why: 'Nothing can be written in it.' };
  el.focus({ preventScroll: true });
  let active = document.activeElement;
  while (active && active.shadowRoot && active.shadowRoot.activeElement) active = active.shadowRoot.activeElement;
  if (active !== el && !(active && active.contains(el))) return { why: 'It does not take the keyboard.' };
  if (el.select) el.select(); else getSelection().selectAllChildren(el);
  return { filled: (el.value ?? el.textContent) !== '' };
}";

/// What a field says.
const SAYS: &str =
    "function () { return String(this.value ?? this.innerText ?? '').trim().slice(0, 200); }";

/// What one step of an act gave; an error is how the act went.
pub(crate) type Step<T> = Result<T, Outcome>;

fn failed<T>(why: impl Into<String>) -> Step<T> {
    Err(Outcome::Failed(why.into()))
}

/// What's known of a page that an agent read.
#[derive(Default)]
struct Known {
    /// Which load of the page it's of: numbers mean nothing in another.
    loader: String,
    nodes: HashSet<i64>,
    /// The fields that hold secrets, also once a page shows them as typed.
    secrets: HashSet<i64>,
}

/// What agents' acts share.
#[derive(Default)]
pub(crate) struct Desk {
    calls: AtomicI32,
    waiting: Mutex<HashMap<c_int, Sender<Result<Value, String>>>>,
    /// The tabs agents act on, with what listens for the steps' answers.
    tabs: Mutex<HashMap<Tab, (Known, Registration)>>,
    /// The tabs where one acts right now.
    acting: Mutex<HashSet<Tab>>,
    /// The calls going on, and whether the person stopped each.
    under_way: Mutex<HashMap<u64, bool>>,
    /// The tabs whose frames are looked at right now, with what reaches the
    /// frames that Chromium runs apart from their page, as other sites' are.
    apart: Mutex<HashMap<Tab, Vec<String>>>,
    /// The tabs the person points at.
    pub(crate) pointing: Mutex<HashMap<Tab, crate::point::Watch>>,
}

impl Desk {
    /// The number of the next step. Chromium wants them to go up.
    pub(crate) fn number(&self) -> i32 {
        self.calls.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Hands `answer` to whoever waits for the step numbered `id`.
    fn answer(&self, id: c_int, answer: Result<Value, String>) {
        let asked = held(&self.waiting).remove(&id);
        if let Some(asked) = asked {
            // Fails only when nobody waits any more.
            let _ = asked.send(answer);
        }
    }

    /// Whether an agent acts on `tab` right now.
    pub(crate) fn acts(&self, tab: Tab) -> bool {
        held(&self.acting).contains(&tab)
    }

    /// Ends `call`, if it's going on, before its next step.
    pub(crate) fn halt(&self, call: u64) {
        if let Some(halted) = held(&self.under_way).get_mut(&call) {
            *halted = true;
        }
    }

    /// `tab` closed.
    pub(crate) fn forget(&self, tab: Tab) {
        held(&self.pointing).remove(&tab);
        let before = held(&self.tabs).remove(&tab);
        drop(before);
    }
}

/// Something to do on the browser's thread, once.
pub(crate) type Job = Arc<Mutex<Option<Box<dyn FnOnce(&Arc<Browsing>) + Send>>>>;

wrap_task! {
    struct Errand { browsing: Arc<Browsing>, job: Job }
    impl Task {
        fn execute(&self) {
            let job = held(&self.job).take();
            if let Some(job) = job { job(&self.browsing); }
        }
    }
}

wrap_dev_tools_message_observer! {
    struct Answers { browsing: Arc<Browsing>, tab: Tab }
    impl DevToolsMessageObserver {
        // What frames apart from their page say comes only here. All else
        // goes on to the method below.
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>)
            -> c_int {
            let desk = &self.browsing.desk;
            let mut apart = held(&desk.apart);
            let Some(found) = apart.get_mut(&self.tab) else {
                return 0;
            };
            let told: Value = message
                .and_then(|message| serde_json::from_slice(message).ok())
                .unwrap_or_default();
            if told["method"] == "Target.attachedToTarget" {
                let session = told["params"]["sessionId"].as_str();
                found.extend(session.map(str::to_owned));
                return 1;
            }
            drop(apart);
            let id = told["id"].as_i64().and_then(|id| c_int::try_from(id).ok());
            let (Some(id), true) = (id, told["sessionId"].is_string()) else {
                return 0;
            };
            desk.answer(id, match told.get("error") {
                Some(error) => Err(reason(error)),
                None => Ok(told["result"].clone()),
            });
            1
        }

        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, id: c_int,
            success: c_int, result: Option<&[u8]>) {
            let value: Value = result
                .and_then(|result| serde_json::from_slice(result).ok())
                .unwrap_or_default();
            let answer = if success != 0 { Ok(value) } else { Err(reason(&value)) };
            self.browsing.desk.answer(id, answer);
        }
    }
}

/// Why a step failed, by the browser's `error`.
fn reason(error: &Value) -> String {
    let message = error["message"].as_str();
    message.unwrap_or("The page didn't answer").to_owned()
}

/// The ids of all frames in `tree`, as `Page.getFrameTree` gives it.
fn frames_in(tree: &Value) -> Vec<&str> {
    let mut found: Vec<&str> = tree["frame"]["id"].as_str().into_iter().collect();
    let inside = tree["childFrames"].as_array();
    found.extend(inside.into_iter().flatten().flat_map(frames_in));
    found
}

/// Does `act` to `tab` on a thread of its own, and tells the window how it
/// went.
pub(crate) fn start(browsing: &Arc<Browsing>, call: u64, tab: Tab, sites: Vec<String>, act: Act) {
    let hand = Hand {
        browsing: Arc::clone(browsing),
        tab,
        sites: Some(sites),
        call: Some(call),
    };
    held(&browsing.desk.acting).insert(tab);
    held(&browsing.desk.under_way).insert(call, false);
    std::thread::spawn(move || {
        let outcome = hand.act(&act).unwrap_or_else(|outcome| outcome);
        // From here on nothing is done to the page but to leave it as the
        // person has it, also after a Stop.
        held(&hand.browsing.desk.under_way).remove(&call);
        hand.rest();
        held(&hand.browsing.desk.acting).remove(&tab);
        let told = serde_json::to_string(&outcome)
            .map_err(std::io::Error::other)
            .and_then(|text| send_with(hand.browsing.socket(), &Tell::Acted(call), &text));
        if told.is_err() {
            hand.browsing.tell(&Tell::Acted(call));
        }
    });
}

/// One load of a page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Load {
    frame: String,
    loader: String,
}

/// An agent's hand on a tab, or the person's who points.
pub(crate) struct Hand {
    pub(crate) browsing: Arc<Browsing>,
    pub(crate) tab: Tab,
    /// The sites an agent may use; none for the person, who may all.
    pub(crate) sites: Option<Vec<String>>,
    /// The agent's call it does; none for the person's.
    pub(crate) call: Option<u64>,
}

impl Hand {
    /// Whether the person stopped the call this does.
    fn halted(&self) -> bool {
        self.call.is_some_and(|call| {
            let under_way = held(&self.browsing.desk.under_way);
            under_way.get(&call).copied().unwrap_or(false)
        })
    }

    /// Does `job` on the browser's thread and waits for it. All that is
    /// done to a page goes through here, so a stopped call ends here.
    fn ui<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Arc<Browsing>) -> T + Send + 'static,
    ) -> Step<T> {
        if self.halted() {
            return failed("The person stopped this.");
        }
        let (say, said) = channel();
        let job: Job = Arc::new(Mutex::new(Some(Box::new(move |browsing| {
            // Fails only when nobody waits any more.
            let _ = say.send(job(browsing));
        }))));
        let mut errand = Errand::new(Arc::clone(&self.browsing), job);
        post_task(ThreadId::UI, Some(&mut errand));
        said.recv_timeout(STEP)
            .or_else(|_| failed("The browser didn't answer."))
    }

    /// Does `job` with the tab's browser.
    fn host<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Arc<Browsing>, &BrowserHost) -> T + Send + 'static,
    ) -> Step<T> {
        let tab = self.tab;
        self.ui(move |browsing| {
            let host = browsing.browser(tab)?.host()?;
            Some(job(browsing, &host))
        })?
        .ok_or_else(|| Outcome::Failed("The page was closed.".to_owned()))
    }

    /// Takes one step of the browser's own, and waits for its answer.
    ///
    /// `method` is always one of this file's: nothing of an agent's gets
    /// here but as a value in `params`.
    pub(crate) fn step(&self, method: &'static str, params: Value) -> Step<Value> {
        self.step_in(None, method, params)
    }

    /// Takes one step in `frame`, one of [`Desk::apart`], or in the page.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the steps write their values in place"
    )]
    fn step_in(&self, frame: Option<&str>, method: &'static str, params: Value) -> Step<Value> {
        let desk = &self.browsing.desk;
        let id = desk.number();
        let (say, said) = channel();
        held(&desk.waiting).insert(id, say);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(frame) = frame {
            message["sessionId"] = frame.into();
        }
        let message = message.to_string();
        let sent = self.host(move |_, host| host.send_dev_tools_message(Some(message.as_bytes())));
        let begun = Instant::now();
        let answer = loop {
            if !matches!(sent, Ok(1)) {
                break failed("The page didn't answer.");
            }
            if self.halted() {
                break failed("The person stopped this.");
            }
            match said.recv_timeout(AGAIN) {
                Ok(Ok(value)) => break Ok(value),
                Ok(Err(why)) => break failed(format!("That didn't work: {why}.")),
                // A page that asks something answers nothing else.
                Err(RecvTimeoutError::Timeout) if self.asks().is_none() => {
                    if begun.elapsed() > STEP {
                        break failed("The page is busy and didn't answer.");
                    }
                }
                Err(_) => break self.no_question().map(|()| Value::Null),
            }
        };
        held(&desk.waiting).remove(&id);
        answer
    }

    /// What the page asks the person, if it does.
    fn asks(&self) -> Option<String> {
        self.browsing.asks(self.tab)
    }

    fn no_question(&self) -> Step<()> {
        self.asks().map_or(Ok(()), |text| {
            failed(format!(
                "The page asks: \"{text}\" and waits. Use answer first."
            ))
        })
    }

    /// Listens for the answers to this tab's steps.
    pub(crate) fn listen(&self) -> Step<()> {
        let tab = self.tab;
        self.host(move |browsing, host| {
            if !held(&browsing.desk.tabs).contains_key(&tab) {
                let mut answers = Answers::new(Arc::clone(browsing), tab);
                if let Some(listening) = host.add_dev_tools_message_observer(Some(&mut answers)) {
                    held(&browsing.desk.tabs).insert(tab, (Known::default(), listening));
                }
            }
        })
    }

    /// Makes the tab ready to be acted on, seen or not.
    fn wake(&self) -> Step<()> {
        self.listen()?;
        self.host(move |_, host| {
            host.was_hidden(0);
            host.set_focus(1);
        })?;
        // A page whose view has no keyboard would close its menus.
        self.no_question()?;
        self.step(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )?;
        Ok(())
    }

    /// Leaves the tab as the person has it.
    fn rest(&self) {
        let tab = self.tab;
        // Fails only when the tab is gone.
        let _ = self.host(move |browsing, host| browsing.rest(tab, host));
    }

    /// Waits until the page has loaded, or asks something.
    fn settle(&self, most: Duration) {
        let begun = Instant::now();
        while begun.elapsed() < most && self.asks().is_none() && !self.halted() {
            match self.browsing.standing(self.tab) {
                Some(page)
                    if page.loading || (page.address.is_empty() && page.failed.is_none()) =>
                {
                    std::thread::sleep(AGAIN);
                }
                _ => break,
            }
        }
    }

    /// The page as it's loaded now, if its site is one of those allowed.
    pub(crate) fn load(&self) -> Step<Load> {
        self.no_question()?;
        if let Some(why) = self
            .browsing
            .standing(self.tab)
            .and_then(|page| page.failed)
        {
            return failed(format!("The page didn't open: {why}."));
        }
        let tree = self.step("Page.getFrameTree", json!({}))?;
        let frame = &tree["frameTree"]["frame"];
        let text = |name: &str| frame[name].as_str().unwrap_or_default().to_owned();
        let site = text("securityOrigin");
        let web = site.starts_with("http://") || site.starts_with("https://");
        if self.sites.is_some() && !web {
            return failed("This page is of no site that agents can use.");
        }
        if self
            .sites
            .as_ref()
            .is_some_and(|sites| !sites.contains(&site))
        {
            return Err(Outcome::Elsewhere(site));
        }
        Ok(Load {
            frame: text("id"),
            loader: text("loaderId"),
        })
    }

    /// Runs `function`, one of this file's, on `node` or the page, and
    /// returns what it gives.
    pub(crate) fn run(
        &self,
        load: &Load,
        node: Option<i64>,
        function: &'static str,
        arguments: &[Value],
    ) -> Step<Value> {
        let world = self.step(
            "Page.createIsolatedWorld",
            json!({ "frameId": load.frame, "worldName": "harlo" }),
        )?;
        let world = &world["executionContextId"];
        let arguments: Vec<Value> = arguments.iter().map(|a| json!({ "value": a })).collect();
        let mut call = json!({
            "functionDeclaration": function, "arguments": arguments, "returnByValue": true,
        });
        if let Some(node) = node {
            let found = self.step(
                "DOM.resolveNode",
                json!({ "backendNodeId": node, "executionContextId": world }),
            )?;
            call["objectId"] = found["object"]["objectId"].clone();
        } else {
            call["executionContextId"] = world.clone();
        }
        let given = self.step("Runtime.callFunctionOn", call)?;
        if let Some(object) = given["exceptionDetails"].as_object() {
            return failed(format!("The page got in the way: {}.", object["text"]));
        }
        let value = given["result"]["value"].clone();
        match value["why"].as_str() {
            Some(why) => failed(why),
            None => Ok(value),
        }
    }

    /// The page's tree, with its secrets noted. Also says whether one can be
    /// seen: its page shows it as typed.
    pub(crate) fn scan(&self, load: &Load) -> Step<(Vec<Value>, bool)> {
        let tree = self.step("Accessibility.getFullAXTree", json!({}))?;
        let nodes = tree["nodes"].as_array().cloned().unwrap_or_default();
        let mut secrets = HashSet::new();
        let mut seen = false;
        for (at, field) in fields(&nodes).into_iter().enumerate() {
            let before = self.known(load, |known| known.secrets.contains(&field.node));
            let (secret, covered) = if at < FIELDS {
                self.field(None, field.node)?
            } else {
                (true, true)
            };
            if secret || before {
                secrets.insert(field.node);
                seen |= field.filled && !covered;
            }
        }
        self.known(load, |known| known.secrets.extend(secrets));
        Ok((nodes, seen))
    }

    /// Whether the page shows a secret as typed. Its frames count too, as
    /// a picture shows them: a shop's card fields are often another site's.
    ///
    /// Frames that can't be looked at fail this: what they show isn't known.
    pub(crate) fn shows_secret(&self, load: &Load) -> Step<bool> {
        if self.scan(load)?.1 {
            return Ok(true);
        }
        let mut shown = self.frames_show(load);
        // One that went or loaded meanwhile is there, or not, the next time.
        if shown.is_err() {
            shown = self.frames_show(load);
        }
        if shown.is_err() && !self.halted() {
            self.no_question()?;
            return failed(
                "A frame on the page couldn't be checked for passwords and card numbers, so no \
                 picture was taken. Try again in a moment, or read the page instead.",
            );
        }
        shown
    }

    fn frames_show(&self, load: &Load) -> Step<bool> {
        let desk = &self.browsing.desk;
        // The browser tells of a frame once, so one that's reachable already
        // would go unseen.
        self.reach_frames(None, false)?;
        held(&desk.apart).insert(self.tab, Vec::new());
        let shown = self.any_frame_shows(load);
        held(&desk.apart).remove(&self.tab);
        // It fails only when the tab is gone, or the call was stopped: then
        // the frames stay reachable, to nobody, until the next picture.
        let _ = self.reach_frames(None, false);
        shown
    }

    fn any_frame_shows(&self, load: &Load) -> Step<bool> {
        let mut looked = 0;
        // The page first, then each frame that runs apart from it, which can
        // hold more such frames.
        let mut apart: Option<String> = None;
        for next in 0.. {
            let within = apart.as_deref();
            self.reach_frames(within, true)?;
            let tree = self.step_in(within, "Page.getFrameTree", json!({}))?;
            for frame in frames_in(&tree["frameTree"]) {
                if frame == load.frame {
                    continue; // the page itself, looked at already
                }
                looked += 1;
                if looked > FRAMES || self.frame_shows(within, frame)? {
                    return Ok(true);
                }
            }
            apart = (held(&self.browsing.desk.apart).get(&self.tab))
                .and_then(|found| found.get(next).cloned());
            if apart.is_none() {
                break;
            }
        }
        Ok(false)
    }

    /// Makes the frames apart from `within`, or from the page, reachable or
    /// not. The browser tells of each before it answers.
    fn reach_frames(&self, within: Option<&str>, reach: bool) -> Step<()> {
        let mut how = json!({
            "autoAttach": reach, "waitForDebuggerOnStart": false, "flatten": true,
        });
        if reach {
            how["filter"] = json!([{ "type": "iframe" }]);
        }
        self.step_in(within, "Target.setAutoAttach", how).map(drop)
    }

    /// Whether `frame` shows a secret as typed.
    fn frame_shows(&self, within: Option<&str>, frame: &str) -> Step<bool> {
        let of = json!({ "frameId": frame });
        let tree = self.step_in(within, "Accessibility.getFullAXTree", of)?;
        let nodes = tree["nodes"].as_array().map_or(&[][..], Vec::as_slice);
        let filled = fields(nodes).into_iter().filter(|field| field.filled);
        for (at, field) in filled.enumerate() {
            if at >= FIELDS || matches!(self.field(within, field.node)?, (true, false)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether field `node`, of the page or a frame apart from it, holds a
    /// secret, and shows it as dots.
    fn field(&self, within: Option<&str>, node: i64) -> Step<(bool, bool)> {
        let of = json!({ "backendNodeId": node });
        let told = self.step_in(within, "DOM.describeNode", of)?;
        // Names and values take turns.
        let words: Vec<&str> = told["node"]["attributes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let attribute = |name: &str| {
            words
                .as_chunks::<2>()
                .0
                .iter()
                .find(|[called, _]| called.eq_ignore_ascii_case(name))
                .map(|[_, value]| (*value).to_owned())
        };
        let covered = attribute("type").is_some_and(|t| t.eq_ignore_ascii_case("password"));
        Ok((is_secret(attribute), covered))
    }

    /// Looks at or changes what's known of this load of the page.
    fn known<T: Default>(&self, load: &Load, look: impl FnOnce(&mut Known) -> T) -> T {
        let mut tabs = held(&self.browsing.desk.tabs);
        let Some((known, _)) = tabs.get_mut(&self.tab) else {
            return T::default();
        };
        if known.loader != load.loader {
            *known = Known {
                loader: load.loader.clone(),
                ..Known::default()
            };
        }
        look(known)
    }

    /// The page as text.
    fn read(&self) -> Step<String> {
        // A page that leaves while it's read is read again where it went.
        for _ in 0..3 {
            let load = self.load()?;
            let (nodes, _) = self.scan(&load)?;
            let secrets = self.known(&load, |known| known.secrets.clone());
            let read = outline(&nodes, &secrets);
            if self.load()? == load {
                self.known(&load, |known| known.nodes = read.nodes);
                let page = self.browsing.standing(self.tab).unwrap_or_default();
                let loading = if page.loading {
                    "\n(Still loading.)"
                } else {
                    ""
                };
                return Ok(format!(
                    "{}\n{}{loading}\n\n{}",
                    page.title,
                    plain_address(&page.address),
                    read.text
                ));
            }
            self.settle(LOADING);
        }
        failed("The page keeps changing. Try again in a moment.")
    }

    /// `node`, if the page was read with it.
    fn named(&self, load: &Load, node: i64) -> Step<i64> {
        if self.known(load, |known| known.nodes.contains(&node)) {
            Ok(node)
        } else {
            failed(format!(
                "There's no [{node}] on this page as it was last read. Read it again."
            ))
        }
    }

    fn act(&self, act: &Act) -> Step<Outcome> {
        if *act == Act::Settle {
            // Also the first act of a tab that's only being opened.
            let begun = Instant::now();
            while self.browsing.standing(self.tab).is_none()
                && begun.elapsed() < STEP
                && !self.halted()
            {
                std::thread::sleep(AGAIN);
            }
            std::thread::sleep(START);
            self.settle(LOADING);
            self.no_question()?;
            self.load_seen()?;
            return self.done(String::new());
        }
        self.settle(LOADING);
        self.wake()?;
        match act {
            Act::Settle => {}
            Act::Read => return self.read().map(Outcome::Read),
            Act::Picture => return self.picture(),
            Act::Click(spot) => self.click(*spot)?,
            Act::Fill { node, text } => return self.fill(*node, text),
            Act::Press(name) => self.press(name)?,
            Act::Scroll(screens) => self.scroll(*screens)?,
            Act::Wait { text, seconds } => return self.wait(text, *seconds),
        }
        std::thread::sleep(START);
        self.settle(LOADING);
        self.done(String::new())
    }

    /// Checks the page's site, without a page that's ready to be acted on.
    fn load_seen(&self) -> Step<()> {
        self.wake()?;
        self.load().map(drop)
    }

    /// Says how the page stands, if the agent may know.
    fn done(&self, mut note: String) -> Step<Outcome> {
        if let Some(text) = self.asks() {
            note = format!("The page now asks: \"{text}\" and waits. Use answer.");
        } else {
            match self.load() {
                // It did what it was asked, and the page went elsewhere.
                Err(Outcome::Elsewhere(site)) => {
                    return Ok(Outcome::Done {
                        address: site,
                        title: String::new(),
                        note: "The page went to another site, which the person is asked about \
                               before you use it."
                            .to_owned(),
                    });
                }
                Err(other) => return Err(other),
                Ok(_) => {}
            }
        }
        let page = self.browsing.standing(self.tab).unwrap_or_default();
        Ok(Outcome::Done {
            address: plain_address(&page.address),
            title: page.title,
            note,
        })
    }

    fn picture(&self) -> Step<Outcome> {
        let load = self.load()?;
        if self.shows_secret(&load)? {
            return failed(
                "A password, code or card number shows on the page as typed, so no picture was taken. \
                 Read the page instead.",
            );
        }
        let taken = self.step("Page.captureScreenshot", json!({ "format": "png" }))?;
        if self.load()? != load {
            return failed("The page changed while the picture was taken. Try again.");
        }
        let (width, height) = self.browsing.pixels();
        Ok(Outcome::Picture {
            png: taken["data"].as_str().unwrap_or_default().to_owned(),
            width,
            height,
        })
    }

    fn click(&self, spot: Spot) -> Step<()> {
        let load = self.load()?;
        let at = match spot {
            Spot::Node(node) => self.run(&load, Some(self.named(&load, node)?), PLACE, &[])?,
            Spot::At { x, y } => self.run(&load, None, REACH, &[json!(x), json!(y)])?,
        };
        let (Some(x), Some(y)) = (at["x"].as_f64(), at["y"].as_f64()) else {
            return failed("It couldn't be found on the page.");
        };
        #[expect(clippy::cast_possible_truncation, reason = "a place in the view")]
        let at = MouseEvent {
            x: x.round() as i32,
            y: y.round() as i32,
            modifiers: 0,
        };
        self.host(move |_, host| {
            host.send_mouse_move_event(Some(&at), 0);
            host.send_mouse_click_event(Some(&at), MouseButtonType::LEFT, 0, 1);
            host.send_mouse_click_event(Some(&at), MouseButtonType::LEFT, 1, 1);
        })
    }

    fn fill(&self, node: i64, text: &str) -> Step<Outcome> {
        let load = self.load()?;
        let node = self.named(&load, node)?;
        if self.known(&load, |known| known.secrets.contains(&node)) || self.field(None, node)?.0 {
            return failed(SECRET);
        }
        let ready = self.run(&load, Some(node), FILL, &[json!(text)])?;
        if ready["done"] == true {
            std::thread::sleep(START);
            self.settle(LOADING);
            return self.done(String::new());
        }
        if !text.is_empty() {
            self.step("Input.insertText", json!({ "text": text }))?;
        } else if ready["filled"] == true {
            self.press("Delete")?;
        }
        std::thread::sleep(AGAIN);
        self.settle(LOADING);
        let mut more = String::new();
        // A page that moved on at the last letter has no such field.
        if self.asks().is_none() && self.load().is_ok_and(|now| now == load) {
            let says = self.run(&load, Some(node), SAYS, &[])?;
            let says = says.as_str().unwrap_or_default();
            if !text.trim().starts_with(says) || (says.is_empty() != text.trim().is_empty()) {
                more = format!("The field now says: \"{says}\".");
            }
        }
        self.done(more)
    }

    fn press(&self, name: &str) -> Step<()> {
        self.load()?;
        let found = KEYS
            .iter()
            .find(|(called, _, _)| called.eq_ignore_ascii_case(name));
        let Some((_, code, writes)) = found.copied() else {
            return failed("There's no such key to press.");
        };
        self.host(move |_, host| {
            key(host, code, writes, true, Held::default());
            key(host, code, writes, false, Held::default());
        })
    }

    /// Scrolls what's in the middle of the view by `screens` of its height.
    fn scroll(&self, screens: f64) -> Step<()> {
        self.load()?;
        let (width, height) = self.browsing.pixels();
        #[expect(clippy::cast_possible_truncation, reason = "kept small")]
        let by = (f64::from(height) * 0.9 * screens.clamp(-50.0, 50.0)).round() as i32;
        self.host(move |_, host| {
            let at = MouseEvent {
                x: width / 2,
                y: height / 2,
                modifiers: 0,
            };
            host.send_mouse_wheel_event(Some(&at), 0, -by);
        })?;
        // It glides there.
        std::thread::sleep(START);
        Ok(())
    }

    fn wait(&self, text: &str, seconds: u32) -> Step<Outcome> {
        let wanted = text.to_lowercase();
        let until = Instant::now() + Duration::from_secs(seconds.into());
        loop {
            let load = self.load()?;
            let tree = self.step("Accessibility.getFullAXTree", json!({}))?;
            let secrets = self.known(&load, |known| known.secrets.clone());
            let nodes = tree["nodes"].as_array().cloned().unwrap_or_default();
            if outline(&nodes, &secrets)
                .text
                .to_lowercase()
                .contains(&wanted)
            {
                return self.done(String::new());
            }
            if Instant::now() >= until {
                return failed(format!("\"{text}\" didn't show within {seconds} seconds."));
            }
            std::thread::sleep(LOOK);
        }
    }
}
