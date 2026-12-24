//! Automations: a prompt, a shell command or a Code Mode script the server
//! runs at a time, every so often, or on a cron schedule, whether or not a
//! client is open.
//!
//! They're off until the config turns them on (`"automations": true`). A
//! command or script runs unattended, so making one needs the session's
//! rules to allow it without asking. A command runs in the sandbox that
//! session's own commands run in, unless its rules let that command leave
//! it without asking. A ticker checks once a second for those that are due.

// Rust guideline compliant 2026-10-09

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use harlo_engine::sandbox::Confined;
use harlo_engine::tools::shell::{Ended, execute};
use harlo_engine::{Effect, OUTSIDE_SANDBOX, ascending_id, decide, now};
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::server::{Refusal, Server, lock};
use crate::store::{Error, Store};

/// How long an automation's command or script may run.
const RUN_LIMIT: Duration = Duration::from_secs(600);

/// The shortest interval an automation may repeat at.
const SHORTEST: i64 = 60_000;

/// The most of a run's output kept, in bytes: its end.
const KEPT: usize = 32 * 1024;

/// How many recent prompt runs the history endpoint returns.
const RECENT_RUNS: u32 = 30;

/// How many ended prompt runs of a schedule are kept.
///
/// More than [`RECENT_RUNS`], so the history shows its full page while
/// runs end out of order; a schedule that fires every minute would
/// otherwise keep half a million rows a year.
const KEPT_RUNS: u32 = 100;

/// An authoritative timing preview, without making a schedule.
pub(crate) fn preview(trigger: &Map<String, Value>) -> Result<Value, Refusal> {
    let (trigger, due) = first_due(trigger).map_err(Refusal::Bad)?;
    Ok(json!({ "timeZone": trigger["tz"], "nextDueAt": due }))
}

/// An automation to make, as a client sends it.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct NewAutomation {
    #[serde(rename = "sessionID")]
    session: Option<String>,
    directory: Option<String>,
    name: String,
    trigger: Map<String, Value>,
    action: Map<String, Value>,
}

/// `text` as milliseconds, from words such as "90 seconds" or "2 hours".
fn duration(text: &str) -> Option<i64> {
    let text = text.trim().to_lowercase();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let unit = match unit.trim() {
        "ms" | "millisecond" | "milliseconds" => 1.0,
        "s" | "sec" | "secs" | "second" | "seconds" => 1_000.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
        "d" | "day" | "days" => 86_400_000.0,
        "w" | "week" | "weeks" => 604_800_000.0,
        _ => return None,
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "durations are far below i64's range"
    )]
    Some((number * unit).round() as i64)
}

/// The time zone named `name`, or this computer's.
fn zone(name: Option<&str>) -> (TimeZone, String) {
    if let Some(found) = name.and_then(|n| TimeZone::get(n).ok()) {
        return (found, name.unwrap_or_default().to_owned());
    }
    let local = TimeZone::try_system().unwrap_or(TimeZone::UTC);
    let named = local.iana_name().unwrap_or("UTC").to_owned();
    (local, named)
}

/// When `at` is, in Unix milliseconds: "in 10 minutes" or "10 minutes",
/// "17:30" (its next time), "today 9am" or "tomorrow 09:00", an instant
/// with an offset, or a wall-clock date and time in `tz`.
fn instant(at: &str, tz: &TimeZone) -> Option<i64> {
    instant_from(at, tz, now())
}

/// [`instant`] as seen at Unix milliseconds `now`.
fn instant_from(at: &str, tz: &TimeZone, now: i64) -> Option<i64> {
    let at = at.trim().to_lowercase();
    if let Some(after) = at.strip_prefix("in ") {
        return duration(after).map(|d| now + d);
    }
    if let Some(d) = duration(&at) {
        return Some(now + d);
    }
    if let Ok(t) = at.parse::<jiff::Timestamp>() {
        return Some(t.as_millisecond());
    }
    let today = jiff::Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned_datetime(tz.clone())
        .date();
    let (day, clock, next) = if let Some(clock) = at.strip_prefix("today ") {
        (today, clock, false)
    } else if let Some(clock) = at.strip_prefix("tomorrow ") {
        (today.tomorrow().ok()?, clock, false)
    } else {
        (today, at.as_str(), true)
    };
    let civil = match clock_time(clock) {
        Some(time) => day.to_datetime(time),
        // A date and time, with a T or a space between them.
        None => at
            .parse()
            .or_else(|_| at.replacen(' ', "T", 1).parse())
            .ok()?,
    };
    let due = civil
        .to_zoned_datetime(tz.clone())
        .ok()?
        .timestamp()
        .as_millisecond();
    // A bare time that's passed today means tomorrow's.
    if next && due <= now && clock_time(clock).is_some() {
        let tomorrow = today.tomorrow().ok()?.to_datetime(clock_time(clock)?);
        return Some(
            tomorrow
                .to_zoned_datetime(tz.clone())
                .ok()?
                .timestamp()
                .as_millisecond(),
        );
    }
    Some(due)
}

/// A time of day: "17:30", "9:05", "9am", "5:30 pm" or "noon".
fn clock_time(text: &str) -> Option<jiff::civil::Time> {
    let text = text.trim();
    if text == "noon" {
        return jiff::civil::Time::new(12, 0, 0, 0).ok();
    }
    let (text, half) = match text
        .strip_suffix("am")
        .map(|t| (t, Some(false)))
        .or_else(|| text.strip_suffix("pm").map(|t| (t, Some(true))))
    {
        Some((t, half)) => (t.trim_end(), half),
        None => (text, None),
    };
    let (hour, minute) = text.split_once(':').unwrap_or((text, "0"));
    let (mut hour, minute): (i8, i8) = (hour.parse().ok()?, minute.parse().ok()?);
    if minute.to_string().len() > 2 || !(0..60).contains(&minute) {
        return None;
    }
    if let Some(pm) = half {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if pm { 12 } else { 0 };
    }
    jiff::civil::Time::new(hour, minute, 0, 0).ok()
}

/// The next time `cron` fires in `tz` after Unix milliseconds `after`.
fn next_cron(cron: &str, tz: &TimeZone, after: i64) -> Result<i64, String> {
    let pattern: croner::Cron = cron
        .parse()
        .map_err(|e| format!("\"{cron}\" isn't a cron schedule: {e}"))?;
    let from = jiff::Timestamp::from_millisecond(after)
        .map_err(|e| e.to_string())?
        .to_zoned_datetime(tz.clone());
    pattern
        .find_next_occurrence(&from, false)
        .map(|z| z.timestamp().as_millisecond())
        .map_err(|e| format!("The cron schedule \"{cron}\" never fires: {e}"))
}

/// Checks `trigger`; returns it as kept (with its time zone) and when it
/// first fires.
fn first_due(trigger: &Map<String, Value>) -> Result<(Value, i64), String> {
    let text = |k: &str| trigger.get(k).and_then(Value::as_str).unwrap_or_default();
    let name = trigger.get("tz").and_then(Value::as_str);
    if let Some(name) = name
        && TimeZone::get(name).is_err()
    {
        return Err(format!(
            "Unknown time zone: {name}. Use an IANA name such as America/Toronto."
        ));
    }
    let (tz, tz_name) = zone(name);
    let mut kept = Value::Object(trigger.clone());
    kept["tz"] = json!(tz_name);
    let due = match text("type") {
        "at" => {
            let at = text("at");
            let due = instant(at, &tz).ok_or_else(|| {
                format!(
                    "Invalid time \"{at}\": say \"in 10 minutes\", \"17:30\", \"tomorrow 9am\" \
                     or 2026-10-27 09:00."
                )
            })?;
            if due < now() - 1_000 {
                return Err(format!("Invalid time: \"{at}\" has passed."));
            }
            due
        }
        "every" => {
            let every = text("every");
            let ms = duration(every).ok_or_else(|| {
                format!("\"{every}\" isn't a duration; say \"5 minutes\" or \"2 hours\".")
            })?;
            if ms < SHORTEST {
                return Err(format!(
                    "\"{every}\" is too often: an automation repeats at least 1 minute apart."
                ));
            }
            now() + ms
        }
        "cron" => next_cron(text("cron"), &tz, now())?,
        "event" => {
            // (Whether or not a server is connected: none of them sends
            // events the server fires automations on.)
            return Err(
                "Event triggers aren't available: the server doesn't fire automations on MCP \
                 servers' events. Use at, every or cron."
                    .to_owned(),
            );
        }
        other => return Err(format!("\"{other}\" isn't a trigger: at, every or cron.")),
    };
    Ok((kept, due))
}

/// When `automation` fires next after firing at `due`; `None` when it's
/// done.
fn next_due(automation: &Value, due: i64) -> Option<i64> {
    let trigger = &automation["trigger"];
    let (tz, _) = zone(trigger["tz"].as_str());
    match trigger["type"].as_str() {
        Some("every") => {
            let ms = duration(trigger["every"].as_str()?)?;
            // A run missed while the server was down isn't made up.
            let mut next = due + ms;
            while next <= now() {
                next += ms;
            }
            Some(next)
        }
        Some("cron") => next_cron(trigger["cron"].as_str()?, &tz, now()).ok(),
        _ => None,
    }
}

/// Whether the scheduler fired this run more than a minute after it was due.
fn is_late(run: &Value) -> bool {
    run["firedAt"]
        .as_i64()
        .zip(run["dueAt"].as_i64())
        .is_some_and(|(fired, due)| fired.saturating_sub(due) > 60_000)
}

/// The end of `text`, at most [`KEPT`] bytes.
fn kept(text: &str) -> String {
    if text.len() <= KEPT {
        return text.to_owned();
    }
    let mut from = text.len() - KEPT;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text[from..].to_owned()
}

impl Store {
    /// Makes the automations' table.
    pub(crate) fn make_automations(conn: &rusqlite::Connection) -> Result<(), Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS automation (id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS scheduled_prompt (
                 id TEXT PRIMARY KEY, automation TEXT NOT NULL, session TEXT NOT NULL,
                 name TEXT NOT NULL, due INTEGER NOT NULL, fired INTEGER NOT NULL,
                 status TEXT NOT NULL, message TEXT, detail TEXT
             );
             CREATE INDEX IF NOT EXISTS scheduled_prompt_history
                 ON scheduled_prompt(automation, id DESC);",
        )
    }

    /// Keeps automation `automation`, replacing what was kept under its ID.
    ///
    /// # Errors
    ///
    /// Fails when the write fails.
    pub(crate) fn put_automation(&self, automation: &Value) -> Result<(), Error> {
        self.conn().execute(
            "INSERT INTO automation (id, data) VALUES (?1, ?2)
             ON CONFLICT (id) DO UPDATE SET data = excluded.data",
            rusqlite::params![
                automation["id"].as_str().unwrap_or_default(),
                automation.to_string()
            ],
        )?;
        Ok(())
    }

    /// The automations, oldest first.
    ///
    /// # Errors
    ///
    /// Fails when the read fails.
    pub(crate) fn automations(&self) -> Result<Vec<Value>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT data FROM automation ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut all = Vec::new();
        for row in rows {
            if let Ok(value) = serde_json::from_str(&row?) {
                all.push(value);
            }
        }
        Ok(all)
    }

    /// Removes automation `id`; whether it was there.
    ///
    /// # Errors
    ///
    /// Fails when the write fails.
    pub(crate) fn delete_automation(&self, id: &str) -> Result<bool, Error> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let changed = tx.execute("DELETE FROM automation WHERE id = ?1", [id])?;
        tx.execute(
            "DELETE FROM telegram_delivery WHERE occurrence IN
               (SELECT id FROM scheduled_prompt WHERE automation = ?1)",
            [id],
        )?;
        tx.execute("DELETE FROM telegram_destination WHERE schedule = ?1", [id])?;
        tx.execute("DELETE FROM scheduled_prompt WHERE automation = ?1", [id])?;
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Moves `automation` on from `due` to its next time without running it.
    fn leave_out(&self, automation: &Value, due: i64) -> Result<(), Error> {
        let next = next_due(automation, due).unwrap_or_else(now);
        self.conn().execute(
            "UPDATE automation SET data = json_set(data, '$.nextDueAt', ?3)
             WHERE id = ?1 AND json_extract(data, '$.nextDueAt') = ?2",
            rusqlite::params![automation["id"].as_str(), due, next],
        )?;
        Ok(())
    }

    /// Keeps how automation `id`'s run went. All else it says may have been
    /// changed during the run, and stays as it is now.
    fn end_run(&self, id: &str, late: bool, went: &Went) -> Result<(), Error> {
        let outcome = match (went.ok, late) {
            (false, _) => "failed",
            (true, true) => "late",
            (true, false) => "fired",
        };
        let conn = self.conn();
        conn.execute(
            "UPDATE automation SET data = json_set(data, '$.lastOutcome', ?2,
                 '$.lastOutput', ?3, '$.time.updated', ?4) WHERE id = ?1",
            rusqlite::params![id, outcome, kept(&went.output), now()],
        )?;
        if let Some(state) = &went.state {
            conn.execute(
                "UPDATE automation SET data = json_set(data, '$.state', json(?2)) WHERE id = ?1",
                [id, &state.to_string()],
            )?;
        }
        if went.done {
            // One paused meanwhile is done too: it says so itself.
            conn.execute(
                "UPDATE automation SET data = json_remove(json_set(data, '$.status', 'done'),
                     '$.nextDueAt') WHERE id = ?1",
                [id],
            )?;
        }
        Ok(())
    }

    /// Marks in-flight prompt runs interrupted after a server restart;
    /// returns their IDs.
    pub(crate) fn end_scheduled_prompts(&self) -> Result<Vec<String>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "UPDATE scheduled_prompt SET status = 'interrupted', detail = 'The server stopped.'
             WHERE status IN ('queued', 'running') RETURNING id",
        )?;
        stmt.query_map([], |row| row.get(0))?.collect()
    }
}

/// Removes automation `automation`'s ended prompt runs beyond the newest
/// [`KEPT_RUNS`], with their notices' records: only recent runs are shown.
fn prune_runs(conn: &rusqlite::Connection, automation: &str) -> Result<(), Error> {
    let old = "SELECT id FROM scheduled_prompt
         WHERE automation = ?1 AND status NOT IN ('queued', 'running')
         ORDER BY id DESC LIMIT -1 OFFSET ?2";
    conn.execute(
        &format!("DELETE FROM telegram_delivery WHERE occurrence IN ({old})"),
        rusqlite::params![automation, KEPT_RUNS],
    )?;
    conn.execute(
        &format!("DELETE FROM scheduled_prompt WHERE id IN ({old})"),
        rusqlite::params![automation, KEPT_RUNS],
    )?;
    Ok(())
}

/// A history row, also used in scheduled prompt events.
fn prompt_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id = row.get::<_, String>(0)?;
    Ok(json!({
        "id": id, "automationID": row.get::<_, String>(1)?, "sessionID": row.get::<_, String>(2)?,
        "name": row.get::<_, String>(3)?, "dueAt": row.get::<_, i64>(4)?,
        "firedAt": row.get::<_, i64>(5)?, "status": row.get::<_, String>(6)?,
        "messageID": row.get::<_, Option<String>>(7)?, "detail": row.get::<_, Option<String>>(8)?,
    }))
}
/// How a schedule's command or script went.
struct Went {
    ok: bool,
    /// What it printed, or why it failed.
    output: String,
    /// What a script wants to be given the next time.
    state: Option<Value>,
    /// Whether a script says that it needn't run again.
    done: bool,
}

impl Went {
    /// A run that keeps nothing for the next one.
    fn plainly(ok: bool, output: String) -> Self {
        Self {
            ok,
            output,
            state: None,
            done: false,
        }
    }
}

/// Marks an automation as running until it's dropped.
struct Going(Arc<Server>, String);

impl Going {
    fn start(server: &Arc<Server>, id: &str) -> Self {
        lock(&server.live).automating.insert(id.to_owned());
        Self(Arc::clone(server), id.to_owned())
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        lock(&self.0.live).automating.remove(&self.1);
    }
}

impl Server {
    /// The automations, of project `project` or all.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub(crate) fn automation_list(&self, project: Option<&str>) -> Result<Vec<Value>, Refusal> {
        Ok(self
            .store
            .automations()?
            .into_iter()
            .filter(|a| project.is_none_or(|p| a["projectID"] == p))
            .collect())
    }

    /// Removes automation `id`.
    ///
    /// # Errors
    ///
    /// When there's no such automation.
    pub(crate) fn delete_automation(&self, id: &str) -> Result<(), Refusal> {
        if self.store.delete_automation(id)? {
            Ok(())
        } else {
            Err(Refusal::NotFound(format!("There's no automation {id}.")))
        }
    }

    /// Makes an automation.
    ///
    /// # Errors
    ///
    /// When automations are off, the trigger or action doesn't read, or the
    /// session's rules would make a command or script wait for approval.
    pub(crate) fn create_automation(&self, new: NewAutomation) -> Result<Value, Refusal> {
        let session = new
            .session
            .as_deref()
            .map(|id| self.session(id))
            .transpose()?;
        let directory = session
            .as_ref()
            .map(|s| s.location.directory.clone())
            .or(new.directory)
            .unwrap_or_else(|| {
                dirs::home_dir()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        if !self.folder(&directory).config.automations {
            return Err(Refusal::Bad(
                "Automations are disabled: set \"automations\": true in the config to turn them on."
                    .to_owned(),
            ));
        }
        let (trigger, due) = first_due(&new.trigger).map_err(Refusal::Bad)?;
        let text = |k: &str| {
            new.action
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let action = match text("type") {
            "prompt" => {
                let to = new
                    .action
                    .get("to")
                    .cloned()
                    .or_else(|| session.as_ref().map(|s| json!({ "session": s.id })))
                    .ok_or_else(|| Refusal::Bad("A prompt needs a session to go to.".to_owned()))?;
                json!({ "type": "prompt", "prompt": text("prompt"), "to": to })
            }
            "shell" => {
                self.unattended(session.as_ref(), "shell", text("command"))?;
                json!({ "type": "shell", "command": text("command") })
            }
            "code" => {
                self.unattended(session.as_ref(), "execute", "*")?;
                let mut action = json!({ "type": "code", "code": text("code") });
                if let Some(args) = new.action.get("args") {
                    action["args"] = args.clone();
                }
                action
            }
            other => {
                return Err(Refusal::Bad(format!(
                    "\"{other}\" isn't an action: prompt, shell or code."
                )));
            }
        };
        let created = now();
        let project = session.as_ref().map(|s| s.project_id.clone());
        let mut automation = json!({
            "id": ascending_id("aut"), "name": new.name, "directory": directory,
            "trigger": trigger, "tz": trigger["tz"], "action": action, "status": "active",
            "nextDueAt": due, "runCount": 0, "time": { "created": created, "updated": created },
        });
        if let Some(session) = &session {
            automation["sessionID"] = json!(session.id);
        }
        automation["projectID"] = json!(project.unwrap_or_else(|| "global".to_owned()));
        self.store.put_automation(&automation)?;
        Ok(automation)
    }

    /// Refuses `action` on `resource` unless session `session`'s rules
    /// allow it without asking, as it'll run with no one there.
    fn unattended(
        &self,
        session: Option<&crate::store::Session>,
        action: &str,
        resource: &str,
    ) -> Result<(), Refusal> {
        let Some(session) = session else {
            return Err(Refusal::Bad(format!(
                "A {action} automation needs a session whose rules allow it."
            )));
        };
        let folder = self.folder(&session.location.directory);
        // Unattended mode is checked at each turn's start and can be
        // revoked; an automation outlives it. Its runs, and leaving the
        // sandbox, need rules of their own.
        let own = if harlo_engine::unattended(&session.permissions) {
            Vec::new()
        } else {
            session.permissions.clone()
        };
        let layers: Vec<(String, Vec<harlo_engine::Rule>)> = self
            .plugin_rules()
            .into_iter()
            .chain([
                (
                    harlo_engine::CONFIG.to_owned(),
                    folder.config.permissions.clone(),
                ),
                (harlo_engine::PROJECT.to_owned(), folder.rules.clone()),
                ("saved".to_owned(), self.saved_rules(&session.project_id)),
                ("session".to_owned(), own),
            ])
            .collect();
        let borrowed: Vec<(&str, &[harlo_engine::Rule])> = layers
            .iter()
            .map(|(n, r)| (n.as_str(), r.as_slice()))
            .collect();
        if decide(&borrowed, action, resource).effect == Effect::Allow {
            Ok(())
        } else {
            Err(Refusal::Bad(format!(
                "The session's rules don't let {action} run \"{resource}\" without asking; \
                 allow it first, as it'll run with no one there to approve it."
            )))
        }
    }

    /// Changes automation `id`'s status to `status`; returns it.
    ///
    /// # Errors
    ///
    /// When there's no such automation, or it's done.
    pub(crate) fn set_automation_status(&self, id: &str, status: &str) -> Result<Value, Refusal> {
        let mut automation = self.automation(id)?;
        if automation["status"] == "done" {
            return Err(Refusal::Bad(format!("The automation {id} has finished.")));
        }
        automation["status"] = json!(status);
        automation["time"]["updated"] = json!(now());
        if status == "active"
            && automation["nextDueAt"].as_i64().is_none_or(|d| d < now())
            && let Some(next) = next_due(&automation, now())
        {
            automation["nextDueAt"] = json!(next);
        }
        self.store.put_automation(&automation)?;
        Ok(automation)
    }

    /// Automation `id`.
    ///
    /// # Errors
    ///
    /// When there's no such automation.
    pub(crate) fn automation(&self, id: &str) -> Result<Value, Refusal> {
        self.store
            .automations()?
            .into_iter()
            .find(|a| a["id"] == id)
            .ok_or_else(|| Refusal::NotFound(format!("There's no automation {id}.")))
    }

    /// Returns recent prompt runs, marking the exact one waiting for input.
    pub(crate) fn automation_runs(&self, id: &str) -> Result<Vec<Value>, Refusal> {
        self.automation(id)?;
        let read = || -> Result<Vec<Value>, Error> {
            let conn = self.store.conn();
            let mut stmt = conn.prepare(
                "SELECT * FROM scheduled_prompt WHERE automation = ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(rusqlite::params![id, RECENT_RUNS], prompt_run)?;
            rows.collect()
        };
        let mut rows = read()?;
        let live = lock(&self.live);
        for row in &mut rows {
            if row["status"] == "running"
                && let Some(session) = row["sessionID"].as_str()
                && let Some(run) = live.runs.get(session)
                && run.scheduled.as_deref() == row["id"].as_str()
                && run.waits_for_input()
            {
                row["status"] = json!("blocked");
            }
        }
        Ok(rows)
    }

    /// Records when a prompt reaches its transcript, or when its turn ends.
    pub(crate) fn scheduled_status(
        &self,
        id: &str,
        status: &str,
        detail: Option<&str>,
        message: Option<&str>,
    ) {
        let update = || -> Result<Option<Value>, Error> {
            use rusqlite::OptionalExtension as _;
            let conn = self.store.conn();
            let row = conn
                .query_row(
                    "UPDATE scheduled_prompt SET status = ?2, detail = ?3,
                    message = coalesce(?4, message)
                 WHERE id = ?1 AND status IN ('queued', 'running')
                 RETURNING *",
                    rusqlite::params![id, status, detail.map(kept), message],
                    prompt_run,
                )
                .optional()?;
            if let Some(row) = &row
                && status != "running"
            {
                let outcome = match status {
                    "succeeded" if is_late(row) => "late",
                    "succeeded" => "fired",
                    "interrupted" => "skipped",
                    _ => "failed",
                };
                // An older turn may finish after the schedule has fired again.
                conn.execute(
                    "UPDATE automation SET data = json_set(data, '$.lastOutcome', ?2,
                         '$.lastOutput', ?3, '$.time.updated', ?5) WHERE id = ?1
                         AND json_extract(data, '$.lastPromptRunID') = ?4",
                    rusqlite::params![
                        row["automationID"].as_str(),
                        outcome,
                        detail.map(kept),
                        id,
                        now()
                    ],
                )?;
            }
            Ok(row)
        };
        match update() {
            Ok(Some(row)) => {
                let kind = if status == "running" {
                    "automation.run.started"
                } else {
                    "automation.run.finished"
                };
                let session = row["sessionID"].as_str().filter(|id| !id.is_empty());
                self.emit(
                    kind,
                    row.clone(),
                    None,
                    (status != "running").then_some(session).flatten(),
                );
            }
            Ok(None) => {}
            Err(error) => tracing::error!(%error, id, "couldn't update a scheduled prompt"),
        }
    }

    /// Queues a recorded scheduled prompt without reporting a successful turn.
    fn fire_prompt(self: &Arc<Self>, automation: &Value, id: &str, due: i64) {
        let action = &automation["action"];
        let session = action["to"]["session"].as_str().unwrap_or_default();
        let prompt = action["prompt"].as_str().unwrap_or_default();
        self.emit(
            "automation.run.queued",
            json!({
                "id": id, "automationID": automation["id"], "sessionID": session,
                "name": automation["name"], "dueAt": due, "firedAt": automation["lastRunAt"],
                "status": "queued",
            }),
            None,
            None,
        );
        lock(&self.live).scheduled.insert(id.to_owned());
        // A session made for the schedule waits in the archive until its
        // first run, and a run in an archived one should be seen: either
        // way, it comes back to the lists.
        if self
            .store
            .session(session)
            .ok()
            .flatten()
            .is_some_and(|s| s.time.archived.is_some())
            && let Err(error) = self.archive_session(session, false)
        {
            tracing::warn!(%error, session, "couldn't bring a scheduled run's session back");
        }
        if let Err(error) = self.prompt(
            session,
            Some(id.to_owned()),
            prompt,
            "queue",
            Vec::new(),
            Vec::new(),
        ) {
            lock(&self.live).scheduled.remove(id);
            self.scheduled_status(id, "failed", Some(&error.to_string()), None);
            crate::telegram::deliver(self, id);
        }
    }

    /// Marks automation `automation`, due at `due`, as run: counted, and
    /// moved on to its next time or done. Kept before it runs, so a long
    /// run isn't started twice.
    fn mark(
        &self,
        mut automation: Value,
        due: i64,
    ) -> Result<Option<(Value, Option<String>)>, Error> {
        let previous_status = automation["time"]["updated"].as_i64();
        let runs = automation["runCount"].as_u64().unwrap_or_default();
        automation["runCount"] = json!(runs + 1);
        let fired = now();
        automation["lastRunAt"] = json!(fired);
        if let Some(next) = next_due(&automation, due) {
            automation["nextDueAt"] = json!(next);
        } else {
            automation["status"] = json!("done");
            if let Some(a) = automation.as_object_mut() {
                a.remove("nextDueAt");
            }
        }
        let id = (automation["action"]["type"] == "prompt").then(|| ascending_id("msg"));
        if let Some(id) = &id {
            automation["lastPromptRunID"] = json!(id);
            if let Some(fields) = automation.as_object_mut() {
                fields.remove("lastOutcome");
                fields.remove("lastOutput");
            }
        }
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        // Pause, deletion, or a completion may have changed the row since the tick read it.
        let changed = tx.execute(
            "UPDATE automation SET data = ?2 WHERE id = ?1
                AND json_extract(data, '$.status') = 'active'
                AND json_extract(data, '$.nextDueAt') = ?3
                AND json_extract(data, '$.time.updated') IS ?4",
            rusqlite::params![
                automation["id"].as_str(),
                automation.to_string(),
                due,
                previous_status
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let Some(id) = id else {
            tx.commit()?;
            return Ok(Some((automation, None)));
        };
        tx.execute(
            "INSERT INTO scheduled_prompt (id, automation, session, name, due, fired, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued')",
            rusqlite::params![
                id,
                automation["id"].as_str(),
                automation["action"]["to"]["session"]
                    .as_str()
                    .unwrap_or_default(),
                automation["name"].as_str().unwrap_or_default(),
                due,
                fired
            ],
        )?;
        prune_runs(&tx, automation["id"].as_str().unwrap_or_default())?;
        tx.commit()?;
        Ok(Some((automation, Some(id))))
    }

    /// Runs marked automation `automation`, which was due at `due`, and
    /// keeps how it went.
    async fn fire(self: &Arc<Self>, automation: Value, due: i64) {
        let runs = automation["runCount"].as_u64().unwrap_or(1) - 1;
        let late = automation["lastRunAt"].as_i64().unwrap_or_else(now) - due > 60_000;
        let ran = self.run_action(&automation, runs).await;
        let id = automation["id"].as_str().unwrap_or_default();
        if let Err(error) = self.store.end_run(id, late, &ran) {
            tracing::error!(%error, id, "couldn't keep how a schedule's run went");
        }
    }

    /// Does what `automation` does.
    async fn run_action(self: &Arc<Self>, automation: &Value, runs: u64) -> Went {
        let directory = automation["directory"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let action = automation["action"].clone();
        match action["type"].as_str() {
            Some("shell") => {
                let command = action["command"].as_str().unwrap_or_default();
                let session = automation["sessionID"].as_str();
                let confined = self.confinement(session, &directory, command).await;
                let ran = execute(
                    command,
                    Path::new(&directory),
                    confined.as_ref(),
                    Some(RUN_LIMIT),
                    &CancellationToken::new(),
                )
                .await;
                let (ok, output) = match ran.ended {
                    Ended::Exited(Some(0)) => (true, ran.output),
                    Ended::Exited(code) => (
                        false,
                        format!("{}\n\nExit code: {}", ran.output, code.unwrap_or(-1)),
                    ),
                    Ended::TimedOut => (false, format!("{}\n\nIt ran out of time.", ran.output)),
                    Ended::Stopped => (false, ran.output),
                    Ended::NotStarted(why) => (false, why),
                };
                Went::plainly(ok, output)
            }
            Some("code") => self.run_code(automation, runs).await,
            _ => Went::plainly(false, "It has no action.".to_owned()),
        }
    }

    /// The sandbox scheduled `command` runs in, in `directory`: the one a
    /// command of session `session` runs in. None where commands aren't
    /// confined, or where that session's rules let this command leave the
    /// sandbox without asking.
    ///
    /// An agent whose commands are confined can make an automation, so
    /// what an automation runs is held to the same.
    async fn confinement(
        &self,
        session: Option<&str>,
        directory: &str,
        command: &str,
    ) -> Option<Confined> {
        let skills = self.skills_for(directory).await;
        let sandbox = self.sandbox(&skills)?;
        let session = session.and_then(|id| self.session(id).ok());
        if self
            .unattended(session.as_ref(), OUTSIDE_SANDBOX, command)
            .is_ok()
        {
            return None;
        }
        Some(sandbox.confine(Path::new(directory), command))
    }

    /// Runs `automation`'s Code Mode script, and sends what it asks to send.
    async fn run_code(self: &Arc<Self>, automation: &Value, runs: u64) -> Went {
        let session = automation["sessionID"].as_str().map(str::to_owned);
        let directory = session
            .as_deref()
            .and_then(|s| self.store.session(s).ok().flatten())
            .map(|s| s.location.directory);
        let links = match directory {
            Some(directory) => self.mcp_ready(&directory).await,
            None => Vec::new(),
        };
        let catalog = crate::code::ServerCatalog::new(Arc::clone(self), session, links);
        let input = json!({
            "state": automation.get("state").cloned().unwrap_or(Value::Null),
            "now": now(), "runs": runs, "args": automation["action"]["args"].clone(),
        });
        let code = automation["action"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let ran = harlo_engine::codemode::run(
            &catalog,
            &code,
            &input,
            RUN_LIMIT,
            &CancellationToken::new(),
            &|_| {},
        )
        .await;
        let (text, _) = ran.text();
        let Ok(value) = &ran.value else {
            return Went::plainly(false, text);
        };
        let value = value.clone().unwrap_or(Value::Null);
        let mut went = Went {
            ok: true,
            output: text,
            state: value.get("state").cloned(),
            done: value["done"] == true,
        };
        if let Some(prompt) = value["send"]["prompt"].as_str()
            && let Some(session) = automation["sessionID"].as_str()
        {
            match self.prompt(session, None, prompt, "queue", Vec::new(), Vec::new()) {
                Ok(_) => went.output = format!("Sent to session {session}.\n\n{}", went.output),
                Err(why) => {
                    went.ok = false;
                    went.output = why.to_string();
                }
            }
        }
        went
    }

    /// Runs `automation`, which was due at `due`, unless its command or
    /// script still runs from the last time: this occurrence is then left
    /// out.
    ///
    /// Two at once would work on the same files, and a script's would each
    /// return a state that knows nothing of the other's. A prompt waits for
    /// its turn instead.
    fn occur(self: &Arc<Self>, automation: Value, due: i64) -> Result<(), Error> {
        let id = automation["id"].as_str().unwrap_or_default();
        if lock(&self.live).automating.contains(id) {
            return self.store.leave_out(&automation, due);
        }
        match self.mark(automation, due)? {
            Some((marked, Some(id))) => self.fire_prompt(&marked, &id, due),
            Some((marked, None)) => {
                let going = Going::start(self, marked["id"].as_str().unwrap_or_default());
                let server = Arc::clone(self);
                tokio::spawn(async move {
                    server.fire(marked, due).await;
                    drop(going);
                });
            }
            None => {}
        }
        Ok(())
    }

    /// Fires the automations that are due.
    fn tick(self: &Arc<Self>) {
        let Ok(all) = self.store.automations() else {
            return;
        };
        for automation in all {
            let due = automation["nextDueAt"].as_i64();
            if automation["status"] == "active"
                && let Some(due) = due.filter(|d| *d <= now())
                && let Err(error) = self.occur(automation, due)
            {
                tracing::error!(%error, "couldn't start a scheduled run");
            }
        }
    }

    /// Starts checking once a second for automations that are due.
    pub fn start_automations(self: &Arc<Self>) {
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                every.tick().await;
                server.tick();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runs_end_keeps_what_changed_meanwhile() {
        let store = crate::Store::in_memory().expect("a store");
        let kept = |store: &Store| store.automations().expect("the list")[0].clone();
        store
            .put_automation(&json!({
                "id": "aut_1", "name": "Renamed", "status": "paused", "runCount": 7,
                "nextDueAt": 99, "time": { "created": 1, "updated": 1 },
            }))
            .expect("kept");
        let went = |state: Option<Value>, done| Went {
            ok: true,
            output: "Counted.".to_owned(),
            state,
            done,
        };
        store
            .end_run("aut_1", false, &went(Some(json!({ "seen": ["a"] })), false))
            .expect("ended");
        let now = kept(&store);
        assert_eq!(
            (&now["name"], &now["status"], &now["runCount"]),
            (&json!("Renamed"), &json!("paused"), &json!(7))
        );
        assert_eq!(now["lastOutcome"], "fired");
        assert_eq!(now["lastOutput"], "Counted.");
        assert_eq!(now["state"], json!({ "seen": ["a"] }));
        assert_eq!(now["nextDueAt"], 99);

        // Without a state of its own, it keeps the one before.
        store
            .end_run("aut_1", true, &went(None, true))
            .expect("ended");
        let now = kept(&store);
        assert_eq!(now["state"], json!({ "seen": ["a"] }));
        assert_eq!(
            (&now["status"], &now["lastOutcome"]),
            (&json!("done"), &json!("late"))
        );
        assert!(now.get("nextDueAt").is_none(), "{now}");
        let gone = store.end_run("aut_gone", false, &went(None, false));
        gone.expect("nothing to end");
    }

    #[test]
    fn only_a_schedules_newest_ended_runs_are_kept() {
        let store = crate::Store::in_memory().expect("a store");
        let conn = store.conn();
        let total = KEPT_RUNS + 5;
        for n in 0..total {
            // The oldest is still running and stays.
            let status = if n == 0 { "running" } else { "succeeded" };
            conn.execute(
                "INSERT INTO scheduled_prompt (id, automation, session, name, due, fired, status)
                 VALUES (?1, 'aut_kept', 'ses', 'Brief', 0, 0, ?2)",
                rusqlite::params![format!("run_{n:04}"), status],
            )
            .expect("a run");
            conn.execute(
                "INSERT INTO telegram_delivery (occurrence, status) VALUES (?1, 'sent')",
                [format!("run_{n:04}")],
            )
            .expect("a notice");
        }
        conn.execute(
            "INSERT INTO scheduled_prompt (id, automation, session, name, due, fired, status)
             VALUES ('run_other', 'aut_other', 'ses', 'Other', 0, 0, 'failed')",
            [],
        )
        .expect("another schedule's run");
        prune_runs(&conn, "aut_kept").expect("pruned");
        let count =
            |sql: &str| -> u32 { conn.query_row(sql, [], |row| row.get(0)).expect("count") };
        assert_eq!(
            count("SELECT count(*) FROM scheduled_prompt WHERE automation = 'aut_kept'"),
            KEPT_RUNS + 1
        );
        assert_eq!(
            count(
                "SELECT count(*) FROM scheduled_prompt WHERE id IN ('run_0000', 'run_0104', 'run_other')"
            ),
            3
        );
        assert_eq!(
            count(
                "SELECT count(*) FROM scheduled_prompt WHERE id BETWEEN 'run_0001' AND 'run_0004'"
            ),
            0
        );
        assert_eq!(
            count("SELECT count(*) FROM telegram_delivery"),
            KEPT_RUNS + 1
        );
    }

    #[test]
    fn durations_and_times_read() {
        assert_eq!(duration("90 seconds"), Some(90_000));
        assert_eq!(duration("2 hours"), Some(7_200_000));
        assert_eq!(duration("soon"), None);
        let utc = TimeZone::UTC;
        assert_eq!(instant("2026-10-27T09:00", &utc), Some(1_793_091_600_000));
        assert!(instant("tomorrow-ish", &utc).is_none());
        assert_eq!(instant("2026-10-27 09:00", &utc), Some(1_793_091_600_000));
    }

    /// Everyday ways of saying when are read in the schedule's time zone.
    #[test]
    fn everyday_times_are_read() {
        let utc = TimeZone::UTC;
        // Tuesday 2026-10-27 at 09:00 UTC.
        let now = 1_793_091_600_000;
        let hour = 3_600_000;
        let at = |text| instant_from(text, &utc, now);
        assert_eq!(at("in 2 minutes"), Some(now + 120_000));
        assert_eq!(at("10 minutes"), Some(now + 600_000));
        assert_eq!(at("17:30"), Some(now + 8 * hour + hour / 2));
        assert_eq!(at("5:30 PM"), Some(now + 8 * hour + hour / 2));
        assert_eq!(at("noon"), Some(now + 3 * hour));
        // A time that's passed today is tomorrow's.
        assert_eq!(at("8:00"), Some(now + 23 * hour));
        assert_eq!(at("today 8am"), Some(now - hour));
        assert_eq!(at("Tomorrow 09:00"), Some(now + 24 * hour));
        assert_eq!(at("tomorrow 12am"), Some(now + 15 * hour));
        for wrong in ["25:00", "9:75", "13pm", "tomorrow", "soonish"] {
            assert_eq!(at(wrong), None, "{wrong}");
        }
        // Wall-clock times are the zone's.
        let toronto = TimeZone::get("America/Toronto").expect("zone");
        assert_eq!(
            instant_from("tomorrow 09:00", &toronto, now),
            Some(now + 24 * hour + 4 * hour)
        );
        let due = next_cron("0 9 * * 1-5", &utc, 1_793_091_600_000).expect("next");
        // From Tuesday 09:00, the next weekday 09:00 is Wednesday's.
        assert_eq!(due, 1_793_091_600_000 + 86_400_000);
        next_cron("nope", &utc, 0).unwrap_err();
    }
}
