//! Starting a run of a stadium with everyone at a seat, as the web app does (its `prepareRun` in app.js hands
//! `Stadium.seatPositions` to the engine). This file sits beside the agent engine and calls only its public
//! functions; the engine itself (`agents.rs`) is not changed.
//!
//! The engine's own `agents::start` reads the optional features of a project (behaviours, queues, alarms, smoke,
//! timetabled doors, placed people, arrivals, scenarios) in private code that cannot be reached from here. So
//! seats are used only for a **plain** model: one in which every key that could carry such a feature is absent or
//! empty. Any other model with seat blocks is started by `agents::start` unchanged and the run carries a warning
//! that people did not start at their seats. That case needs a hook inside `agents::start` (engine workstream).
use crate::agents::{self, Opts, Sim};
use crate::exit_need::Need;
use es_core::{stadium, Model};
use serde_json::Value;

pub const NOT_SEATED: &str = "People did not start at their seats: this project uses optional features (behaviours, placed people, alarms, smoke, timetabled doors or similar) and the Windows app can seat people only in a plain stadium model. The web app seats them; the time here is not the time from the seats.";

/// Beside the time itself and in every export of an SFPE run that carries [`NOT_SEATED`].
pub const TIME_TOO_SHORT: &str =
    "THIS TIME IS LIKELY TO BE TOO SHORT: people did not start at their seats. Do not rely on it.";
/// The same for a steering run, whose time can come out on either side (the test stand: 245 s not seated, 231 s seated).
pub const TIME_NOT_SEATED: &str =
    "DO NOT RELY ON THIS TIME: people did not start at their seats, so it can be too short or too long.";
/// Beside the hand calculation's time wherever it is shown or saved, for a model where people start seated.
pub const HAND_LEAVES_SEATS_OUT: &str = "THIS TIME IS LIKELY TO BE TOO SHORT: the hand calculation leaves the seats out. Everyone starts at the middle of their block or room, so the time to leave the rows is not in it. Do not rely on it.";
/// Beside the exit widths worked out from the number of people alone, for a model where people start seated.
pub const WIDTHS_LEAVE_SEATS_OUT: &str = "THESE WIDTHS ARE LIKELY TO BE TOO SMALL: they leave the seats out. The time people need to leave the rows is not in them. Do not rely on them.";

/// The words that must stand beside the time of this run, if any.
pub fn caution(sim: &Sim) -> Option<&'static str> {
    sim.warnings
        .iter()
        .any(|w| w == NOT_SEATED)
        .then_some(if sim.g.sfpe {
            TIME_TOO_SHORT
        } else {
            TIME_NOT_SEATED
        })
}
/// Do people start seated anywhere: in a seat block, or in a room whose people are counted by its seating?
pub fn starts_seated(m: &Model) -> bool {
    has_seats(m)
        || m.rooms.iter().any(|r| {
            r.seating
                .as_ref()
                .is_some_and(|s| !s.kind.is_empty() && s.kind != "standing")
        })
}
/// The words that must stand beside the hand calculation's time for this model, if any.
pub fn hand_caution(m: &Model) -> Option<&'static str> {
    starts_seated(m).then_some(HAND_LEAVES_SEATS_OUT)
}
/// The words that must stand beside the exit-width report: those of the run it was made from, or, with no finished
/// run, those for widths from the number of people alone.
pub fn widths_caution(m: &Model, need: &Need, sim: Option<&Sim>) -> Option<&'static str> {
    match sim {
        Some(s) if need.has_run => caution(s),
        _ => starts_seated(m).then_some(WIDTHS_LEAVE_SEATS_OUT),
    }
}
/// An export with its caution, if any, as the first line.
pub fn with_caution(caution: Option<&str>, csv: String) -> String {
    match caution {
        Some(c) => format!("\"{c}\"\n{csv}"),
        None => csv,
    }
}
/// An export of this run, with the caution as its first line where there is one.
pub fn export(sim: &Sim, csv: String) -> String {
    with_caution(caution(sim), csv)
}

const TOP: [&str; 14] = [
    "name",
    "floors",
    "rooms",
    "doors",
    "exits",
    "links",
    "obstacles",
    "profiles",
    "params",
    "v",
    "code",
    "ratio",
    "scaleKnown",
    "sketch",
];
const ROOM: [&str; 15] = [
    "id",
    "floor",
    "name",
    "pts",
    "usage",
    "factor",
    "over_ride",
    "seating",
    "speedMod",
    "capacity",
    "profile",
    "mix",
    "rake",
    "stadium",
    "seatXY",
];
const OPENING: [&str; 9] = [
    "id", "floor", "name", "a", "b", "flow", "oneway", "wait", "rowEnds",
];

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}
fn only(v: &Value, known: &[&str]) -> bool {
    v.as_object().is_some_and(|o| {
        o.iter()
            .all(|(k, x)| known.contains(&k.as_str()) || empty(x))
    })
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(|x| x.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[])
}

/// True when nothing in the model can switch on an optional feature of the engine.
pub fn plain(m: &Model) -> bool {
    let Ok(v) = serde_json::to_value(m) else {
        return false;
    };
    only(&v, &TOP)
        && v.get("links").map(empty).unwrap_or(true)
        && list(&v, "rooms").iter().all(|r| only(r, &ROOM))
        && list(&v, "doors").iter().all(|d| only(d, &OPENING))
        && list(&v, "exits").iter().all(|d| only(d, &OPENING))
        && list(&v, "profiles").iter().all(|p| {
            let s = |k: &str| p.get(k).map(empty).unwrap_or(true);
            s("behaviour")
                && s("assist")
                && p.get("group").and_then(|g| g.as_f64()).unwrap_or(1.0) <= 1.0
        })
}

/// Has the model seat blocks (rooms where people start at seats)?
pub fn has_seats(m: &Model) -> bool {
    m.rooms.iter().any(stadium::is_seat_block)
}

/// A small generator for picking seats when fewer people than seats are present (the web app uses Math.random
/// there, so no two of its runs seat the same people either).
struct Pick(u32);
impl Pick {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B79F5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

/// Start an agent run; in a stadium, with everyone at a seat where that can be done (see the note at the top).
/// The second value is true when seats were used.
pub fn start(m: &Model) -> Result<(Sim, bool), String> {
    if !has_seats(m) {
        return agents::start(m).map(|s| (s, false));
    }
    if !plain(m) {
        let mut sim = agents::start(m)?;
        sim.warnings.push(NOT_SEATED.into());
        return Ok((sim, false));
    }
    let g = agents::build(m)?;
    if g.rooms.len() != m.rooms.len() {
        let mut sim = agents::start(m)?;
        sim.warnings.push(NOT_SEATED.into());
        return Ok((sim, false));
    }
    let loads: Vec<u32> = g.rooms.iter().map(|r| r.load).collect();
    let fi = |id: &str| m.floor_index(id).unwrap_or(0);
    let seed = m
        .params
        .extra
        .get("seed")
        .and_then(|s| s.as_f64())
        .unwrap_or(1.0) as u32;
    let mut pick = Pick(seed ^ 0x5EA7);
    let positions = stadium::seat_positions(&m.rooms, &loads, &fi, &mut || pick.next());
    let profiles: Vec<Value> = m
        .profiles
        .iter()
        .map(|p| serde_json::to_value(p).unwrap_or(Value::Null))
        .collect();
    let opts = Opts {
        ext: None,
        positions: Some(positions),
        profiles: None,
    };
    Ok((Sim::new(g, &profiles, &loads, &opts), true))
}

/// Run to the end (or `max_t` seconds), steps of 0.05 s as the web app.
pub fn run(m: &Model, max_t: f64) -> Result<(Sim, bool), String> {
    let (mut sim, seated) = start(m)?;
    while !sim.done && sim.t < max_t {
        sim.step(0.05);
    }
    Ok((sim, seated))
}
