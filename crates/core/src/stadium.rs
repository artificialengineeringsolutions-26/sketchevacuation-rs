//! Stadium seating: the generator (capacity, stands and seats between aisles into stands round a field) and the
//! stadium sketch (a field and stands drawn on a plan). Ported from the web app's `stadium.js` with the same
//! arithmetic, names and project keys, so a stadium saved by the web app opens here with the same seats, rooms,
//! doors, exits and seat rows, and one saved here opens in the web app.
//!
//! `plan` is pure arithmetic; `geometry` and `sketch_geometry` give the rooms, doors, exits and seat rows;
//! `build_generated` and `build_from_sketch` put them in a model as the web app's buttons do.
//!
//! Sources of the design rules are quoted in each rule's `src`. This is a screening tool: the rules were read as
//! summarised there and the output has not been reviewed by a registered fire engineer.

use crate::model::{Model, Obstacle, Opening, Profile, Pt, Room, Seating};
use crate::sfpe;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// One design rule (the web app's `STADIUM_RULES`).
pub struct Rule {
    pub key: &'static str,
    pub name: &'static str,
    pub seat_w: f64,
    pub row_d: f64,
    /// Seats between two aisles, where the rule gives a number.
    pub per_two: Option<u32>,
    pub aisle: f64,
    pub lateral: f64,
    pub src: &'static str,
}

/// Shown with every rule's source until Fire Protection Codes has checked the figures (review of 25 Dec 2026).
pub const RULES_UNCHECKED: &str = "[VERIFY] AES has not checked these figures against a held copy of the documents named. Do not use them for a design.";

impl Rule {
    /// The source as it is shown to the user, with the caution in front.
    pub fn note(&self) -> String {
        format!("{RULES_UNCHECKED} {}", self.src)
    }
}

pub const RULES: [Rule; 3] = [
    Rule {
        key: "FIFA",
        name: "FIFA Stadium Guidelines + Green Guide (international)",
        seat_w: 0.5,
        row_d: 0.8,
        per_two: Some(28),
        aisle: 1.2,
        lateral: 1.2,
        src: "FIFA Football Stadiums Guidelines 5.2.1: seat centres 500 mm, tread depth 800 mm, clearway 400 mm, about 28 seats between gangways (half with one gangway); 2.3: 1.2 m least width on all circulation routes. Green Guide 6th ed.: seat width 500 mm and row depth 800 mm for new stands.",
    },
    Rule {
        key: "NCC",
        name: "NCC 2022 (Australia)",
        seat_w: 0.5,
        row_d: 0.8,
        per_two: None,
        aisle: 1.0,
        lateral: 1.0,
        src: "NCC 2022 I1D4(c): clearance between rows of fixed seats 300 mm where the distance to an aisle is 3.5 m or less, 500 mm where it is more. Aisle 1 m minimum and tiered seating no steeper than 34° (VIC Part I5). Chairs with arms 500 mm centre to centre (NSW I4D19). No national limit on seats between aisles was found (NSW I4D18 sets 16 between two aisles, 8 with one, for entertainment venues). Row depth 800 mm borrowed from FIFA.",
    },
    Rule {
        key: "NFPA",
        name: "NFPA 101 / IBC (USA)",
        seat_w: 0.5,
        row_d: 0.8,
        per_two: None,
        aisle: 1.22,
        lateral: 1.22,
        src: "Aisle accessway between rows: 12 in (305 mm) for up to 14 seats, plus 0.3 in (7.6 mm) for each seat beyond 14, up to 22 in (559 mm); stepped aisle with seats on both sides 48 in (1220 mm) for new work (NFPA 101 Ch. 12 / IFC Ch. 10, as summarised by the Alaska Fire Marshal and CUNY event-safety notes). Seat width and row depth borrowed from FIFA.",
    },
];

/// People per metre per minute on steps and on the level, and the minutes allowed (Green Guide) [VERIFY: edition and
/// section, against a held copy].
pub const FLOW_STEP: f64 = 66.0;
pub const FLOW_LEVEL: f64 = 82.0;
pub const FLOW_MINUTES: f64 = 8.0;
/// NCC 2022 I1D4(b): an aisle step that rises more than 230 mm (and not more than 400 mm) needs an intermediate step.
pub const STEP_ONE: f64 = 0.23;
pub const STEP_TWO: f64 = 0.4;

pub fn rule(key: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.key == key)
}
fn rule_or_fifa(key: &str) -> &'static Rule {
    rule(key).unwrap_or(&RULES[0])
}
/// Clearway between rows the rule asks for, given the distance to an aisle and the seats between aisles.
pub fn rule_clear(r: &Rule, to_aisle: f64, n: f64) -> f64 {
    match r.key {
        "NCC" => {
            if to_aisle <= 3.5 {
                0.3
            } else {
                0.5
            }
        }
        "NFPA" => (0.305 + (n - 14.0).max(0.0) * 0.00762).min(0.559),
        _ => 0.4,
    }
}

/* ------------------------------------------------------------ JavaScript number rules -- */

/// JavaScript's `Math.round` (halves go up).
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}
/// JavaScript's `toFixed(d)`: the exact decimal value, halves rounded away from zero.
pub fn to_fixed(x: f64, d: usize) -> String {
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".into()
        } else if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    let neg = x < 0.0;
    let s = format!("{:.60}", x.abs());
    let dot = s.find('.').unwrap_or(s.len());
    let mut digits: Vec<u8> = s.bytes().filter(|b| *b != b'.').map(|b| b - b'0').collect();
    let keep = dot + d;
    let up = digits.get(keep).copied().unwrap_or(0) >= 5;
    digits.truncate(keep);
    let mut int_len = dot;
    if up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                int_len += 1;
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let mut out = String::new();
    let zero = digits.iter().all(|c| *c == 0);
    if neg && !zero {
        out.push('-');
    }
    for (i, c) in digits.iter().enumerate() {
        if i == int_len {
            out.push('.');
        }
        out.push((b'0' + c) as char);
    }
    out
}
/// `+x.toFixed(d)`
pub fn fixed(x: f64, d: usize) -> f64 {
    let v: f64 = to_fixed(x, d).parse().unwrap_or(x);
    if v == 0.0 {
        0.0
    } else {
        v
    }
}
/// A number as JavaScript prints it in a sentence (8, 2.5).
fn js_num(x: f64) -> String {
    if x.is_finite() && x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}
/// 12345 as "12,345" (the web app's `toLocaleString()` in English).
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn mm(x: f64) -> String {
    js_num(js_round(x * 1000.0))
}

/* ------------------------------------------------------------------------ generator -- */

/// Inputs of the stadium generator (the web app's form; same names in JSON).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub rule: String,
    pub capacity: f64,
    pub stands: f64,
    pub per_aisle: f64,
    /// Rows per stand; `None` (or 0) lets the generator choose.
    #[serde(default)]
    pub rows: Option<f64>,
    pub seat_w: f64,
    pub row_d: f64,
    pub clear: f64,
    pub riser: f64,
    pub aisle: f64,
    pub lateral: f64,
    /// "flow": widen the aisles for the flow in `flow_min`; "min": the rule minimum.
    pub size_aisles: String,
    pub flow_min: f64,
    pub vom_every: f64,
    pub field_l: f64,
    pub field_w: f64,
    #[serde(default)]
    pub wc: f64,
    #[serde(default)]
    pub comp: f64,
    #[serde(default = "hundred")]
    pub attend: f64,
    #[serde(default = "d_sfpe")]
    pub mode: String,
}
fn hundred() -> f64 {
    100.0
}
fn d_sfpe() -> String {
    "sfpe".into()
}

pub fn defaults(rule_key: &str) -> Options {
    let r = rule_or_fifa(rule_key);
    Options {
        rule: r.key.into(),
        capacity: 10000.0,
        stands: 2.0,
        per_aisle: r.per_two.unwrap_or(28) as f64,
        rows: None,
        seat_w: r.seat_w,
        row_d: r.row_d,
        clear: 0.4,
        riser: 0.35,
        aisle: r.aisle,
        lateral: r.lateral,
        size_aisles: "flow".into(),
        flow_min: FLOW_MINUTES,
        vom_every: 1.0,
        field_l: 60.0,
        field_w: 40.0,
        wc: 0.0,
        comp: 0.0,
        attend: 100.0,
        mode: "sfpe".into(),
    }
}

/// All sizes and checks for one set of inputs (the web app's `Stadium.plan`). Lengths in metres.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub rule: String,
    /// Number of stands.
    pub s: usize,
    /// Seats between aisles.
    pub n: usize,
    /// Seat width.
    pub w: f64,
    /// Row depth.
    pub d: f64,
    pub rows: usize,
    pub blocks: usize,
    pub seats_stand: u64,
    pub seats: u64,
    pub target: u64,
    pub aisle: f64,
    pub flow_aisle: f64,
    pub lateral: f64,
    /// Length of a stand (blocks and aisles) and its depth.
    pub l: f64,
    pub dd: f64,
    pub clear: f64,
    pub need_clear: f64,
    pub riser: f64,
    pub slope: f64,
    pub steps: usize,
    pub step_rise: f64,
    pub step_go: f64,
    /// Walking speed on the stepped aisles as a fraction of level speed (SFPE stair table).
    pub frac: f64,
    pub served: u64,
    pub aisle_cap: u64,
    pub field_l: f64,
    pub field_w: f64,
    pub vom_every: usize,
    pub voms: usize,
    pub notes: Vec<String>,
    pub warn: Vec<String>,
    pub height: f64,
    /// Length drawn, for a sketched stand.
    pub lf: Option<f64>,
}

fn or(v: f64, d: f64) -> f64 {
    // JavaScript `v || d`
    if v == 0.0 || v.is_nan() {
        d
    } else {
        v
    }
}

pub fn plan(o: &Options) -> Plan {
    let rule = rule_or_fifa(&o.rule);
    let (mut notes, mut warn) = (vec![], vec![]);
    let s = js_round(or(o.stands, 1.0)).clamp(1.0, 4.0);
    let n = js_round(or(o.per_aisle, 1.0)).max(1.0);
    let (w, d) = (o.seat_w, o.row_d);
    let cap = js_round(or(o.capacity, 1.0)).max(1.0);
    let per_stand = (cap / s).ceil();
    let mut rows = match o.rows {
        Some(r) if r > 0.0 => js_round(r),
        _ => 0.0,
    };
    let blocks;
    if rows != 0.0 {
        blocks = (per_stand / (rows * n)).ceil();
    } else {
        // a stand about three times as long as it is deep
        rows = js_round((per_stand * w / (3.0 * d)).sqrt()).max(1.0);
        blocks = (per_stand / (rows * n)).ceil().max(1.0);
        rows = (per_stand / (blocks * n)).ceil().max(1.0);
    }
    let seats_stand = blocks * rows * n;
    let seats = seats_stand * s;
    // aisles: an inner aisle serves half a block on each side, every row; an end aisle half that
    let served = rows * n;
    let flow_min = or(o.flow_min, FLOW_MINUTES);
    let mut aisle = or(o.aisle, 0.0).max(rule.aisle);
    let flow_aisle = served / (FLOW_STEP * flow_min);
    if o.size_aisles == "flow" && flow_aisle > aisle {
        aisle = (flow_aisle * 20.0).ceil() / 20.0;
    }
    let lateral = or(o.lateral, 0.0).max(rule.lateral);
    let l = blocks * n * w + (blocks + 1.0) * aisle;
    let dd = rows * d;
    // clearway
    let to_aisle = (n / 2.0) * w;
    let need_clear = rule_clear(rule, to_aisle, n);
    let clear = (d - 0.1).min(or(o.clear, 0.0).max(0.2));
    if clear + 1e-9 < need_clear {
        warn.push(format!(
            "Clearway {} mm is less than the {} mm {} asks for with {} seats between aisles.",
            mm(clear),
            mm(need_clear),
            rule.name,
            js_num(n)
        ));
    }
    if let Some(p2) = rule.per_two {
        if n > p2 as f64 {
            warn.push(format!(
                "{} seats between aisles is more than the {} in {}.",
                js_num(n),
                p2,
                rule.name
            ));
        }
    }
    if o.seat_w + 1e-9 < rule.seat_w {
        warn.push(format!(
            "Seat width {} mm is under {} mm.",
            mm(o.seat_w),
            mm(rule.seat_w)
        ));
    }
    if o.row_d + 1e-9 < rule.row_d {
        warn.push(format!(
            "Row depth {} mm is under {} mm.",
            mm(o.row_d),
            mm(rule.row_d)
        ));
    }
    // rake and aisle steps
    let riser = or(o.riser, 0.0).max(0.0);
    let slope = riser.atan2(d) * 180.0 / std::f64::consts::PI;
    let steps = if riser <= STEP_ONE { 1.0 } else { 2.0 };
    if riser > STEP_TWO {
        warn.push(format!("A riser of {} mm per row is over 400 mm: NCC I1D4(b) was only read up to 400 mm, so check the aisle steps.", mm(riser)));
    }
    if slope > 34.0 {
        warn.push(format!("The rake is {}°, steeper than the 34° limit for tiered seating (NCC 2022 VIC Part I5).", to_fixed(slope, 1)));
    }
    let (step_rise, step_go) = (riser / steps, d / steps);
    let frac = if riser > 0.0 {
        sfpe::terrain_fraction("stair", step_rise, step_go)
    } else {
        1.0
    };
    let aisle_cap = (aisle * FLOW_STEP * flow_min).floor();
    if served > aisle_cap {
        warn.push(format!(
            "Each inner aisle serves {} people; at {} people per metre per minute on steps, {} m clears {} in {} min. Widen the aisles or choose “sized for the flow”.",
            js_num(served),
            js_num(FLOW_STEP),
            to_fixed(aisle, 2),
            js_num(aisle_cap),
            js_num(flow_min)
        ));
    }
    // field, enlarged so the stands do not overlap
    let (fl, fw) = (or(o.field_l, 0.0), or(o.field_w, 0.0));
    let field_l = fl.max(if s >= 1.0 { l } else { 0.0 });
    let field_w = fw.max(if s >= 3.0 { l } else { 0.0 });
    if field_l > fl + 0.01 || field_w > fw + 0.01 {
        notes.push(format!(
            "The field was enlarged to {} × {} m so the stands fit around it.",
            to_fixed(field_l, 1),
            to_fixed(field_w, 1)
        ));
    }
    let vom_every = js_round(or(o.vom_every, 1.0)).max(1.0);
    let voms = ((blocks + 1.0) / vom_every).ceil();
    Plan {
        rule: o.rule.clone(),
        s: s as usize,
        n: n as usize,
        w,
        d,
        rows: rows as usize,
        blocks: blocks as usize,
        seats_stand: seats_stand as u64,
        seats: seats as u64,
        target: cap as u64,
        aisle,
        flow_aisle,
        lateral,
        l,
        dd,
        clear,
        need_clear,
        riser,
        slope,
        steps: steps as usize,
        step_rise,
        step_go,
        frac,
        served: served as u64,
        aisle_cap: aisle_cap as u64,
        field_l,
        field_w,
        vom_every: vom_every as usize,
        voms: voms as usize,
        notes,
        warn,
        height: rows * riser,
        lf: None,
    }
}

/// A stand's frame: `o` at the front-left corner of the seating, `u` along the stand, `v` away from the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub name: String,
    /// Prefix of the exit names (a generated stand uses the first word of its name).
    pub tag: Option<String>,
    pub o: Pt,
    pub u: Pt,
    pub v: Pt,
}
impl Frame {
    pub fn at(&self, u: f64, v: f64) -> Pt {
        [
            self.o[0] + self.u[0] * u + self.v[0] * v,
            self.o[1] + self.u[1] * u + self.v[1] * v,
        ]
    }
    /// Corners of the rectangle (u0, v0)-(u1, v1).
    pub fn rect(&self, u0: f64, v0: f64, u1: f64, v1: f64) -> Vec<Pt> {
        vec![
            self.at(u0, v0),
            self.at(u1, v0),
            self.at(u1, v1),
            self.at(u0, v1),
        ]
    }
}

/// Stand frames round the field for the generator.
pub fn frames(p: &Plan) -> Vec<Frame> {
    let (hl, hw, g, l) = (p.field_l / 2.0, p.field_w / 2.0, p.lateral, p.l);
    let f = |name: &str, o: Pt, u: Pt, v: Pt| Frame {
        name: name.into(),
        tag: None,
        o,
        u,
        v,
    };
    let all = vec![
        f("North stand", [-l / 2.0, hw + g], [1.0, 0.0], [0.0, 1.0]),
        f("South stand", [l / 2.0, -hw - g], [-1.0, 0.0], [0.0, -1.0]),
        f("East stand", [hl + g, -l / 2.0], [0.0, 1.0], [1.0, 0.0]),
        f("West stand", [-hl - g, l / 2.0], [0.0, -1.0], [-1.0, 0.0]),
    ];
    all.into_iter().take(p.s).collect()
}

/// What `geometry` and `sketch_geometry` give: plain model objects.
#[derive(Debug, Clone, Default)]
pub struct Built {
    pub rooms: Vec<Room>,
    pub doors: Vec<Opening>,
    pub exits: Vec<Opening>,
    pub obstacles: Vec<Obstacle>,
    /// Per stand: its name and the ids of its front gangway, aisles and blocks.
    pub stands: Vec<StandIds>,
}
#[derive(Debug, Clone, Default)]
pub struct StandIds {
    pub name: String,
    pub gang: String,
    pub aisles: Vec<String>,
    pub blocks: Vec<String>,
}

/// The exits and accessible places of one stand.
#[derive(Debug, Clone)]
pub struct StandExtras {
    pub wc: u32,
    pub comp: u32,
    pub attend: f64,
    pub flow_min: f64,
    /// Aisle numbers (0..=blocks) with an exit at the front gangway.
    pub voms: Vec<usize>,
    /// Aisle numbers with an exit at the back of the aisle.
    pub tops: Vec<usize>,
    /// Exits at both ends of the front gangway.
    pub ends: bool,
}

fn is_wheelchair(q: &Profile) -> bool {
    q.extra.get("figure").and_then(|v| v.as_str()) == Some("wheelchair")
        || q.name.to_lowercase().contains("wheelchair")
}

/// Rooms, doors, exits and seat rows of the generated stadium.
pub fn geometry(
    p: &Plan,
    o: &Options,
    uid: &mut dyn FnMut() -> String,
    floor: &str,
    profiles: &[Profile],
) -> Built {
    let mut out = Built::default();
    let (wc, comp) = (
        or(o.wc, 0.0).max(0.0) as usize,
        or(o.comp, 0.0).max(0.0) as usize,
    );
    for (si, f) in frames(p).iter().enumerate() {
        let share = |t: usize| t / p.s + usize::from(si < t % p.s);
        let voms: Vec<usize> = (0..=p.blocks)
            .filter(|k| k % p.vom_every == 0 || *k == p.blocks)
            .collect();
        let x = StandExtras {
            wc: share(wc) as u32,
            comp: share(comp) as u32,
            attend: o.attend,
            flow_min: o.flow_min,
            voms,
            tops: vec![],
            ends: true,
        };
        stand(f, p, &x, uid, floor, profiles, &mut out);
    }
    out
}

fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// One stand in frame `f`: front gangway, aisles, seat blocks, seat rows and the exits asked for in `x`.
pub fn stand(
    f: &Frame,
    p: &Plan,
    x: &StandExtras,
    uid: &mut dyn FnMut() -> String,
    floor: &str,
    profiles: &[Profile],
    out: &mut Built,
) -> StandIds {
    let at = |u: f64, v: f64| -> Pt {
        let q = f.at(u, v);
        [fixed(q[0], 4), fixed(q[1], 4)]
    };
    let rect =
        |u0: f64, v0: f64, u1: f64, v1: f64| vec![at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)];
    let main = profiles.first().map(|q| q.id.clone()).unwrap_or_default();
    let wcp = profiles.iter().find(|q| is_wheelchair(q));
    let rake = |step: bool| json!({ "step": step, "o": f.o, "v": f.v, "d": p.d, "r": p.riser, "c": p.clear });
    let tag = f
        .tag
        .clone()
        .unwrap_or_else(|| f.name.split(' ').next().unwrap_or("").to_string());
    let room = |id: String, name: String, pts: Vec<Pt>| Room {
        id,
        floor: floor.into(),
        name,
        pts,
        usage: "Circulation only (no occupants)".into(),
        factor: 0.0,
        over_ride: None,
        seating: None,
        extra: obj(json!({ "speedMod": 1, "capacity": 0, "profile": main, "mix": null })),
    };
    let opening = |id: String, name: &str, a: Pt, b: Pt, extra: Value| Opening {
        id,
        floor: floor.into(),
        name: name.into(),
        a,
        b,
        extra: obj(extra),
    };
    let (wcs, cps) = (x.wc as f64, x.comp as f64);
    let attend = x.attend;
    let flow_min = or(x.flow_min, FLOW_MINUTES);
    // wheelchair spaces and their companion seats are on the level front gangway, not in the seat rows
    let mut gang = room(
        uid(),
        format!("{} front gangway", f.name),
        rect(0.0, -p.lateral, p.l, 0.0),
    );
    if wcs + cps > 0.0 {
        gang.usage = "Stadium: fixed seats".into();
        gang.seating = Some(Seating {
            kind: "seats".into(),
            v: obj(json!({
                "basis": "NCC", "seats": 0, "rows": null, "perRow": null, "blocks": 1, "benchLen": null, "benchW": null,
                "standFactor": null, "standArea": null, "roundDown": false, "unusable": 0, "wc": x.wc, "comp": x.comp,
                "P": 1, "S": 1, "attend": attend, "seatW": null, "rowD": null, "gangways": 2, "exitMin": flow_min, "stepped": false
            })),
        });
        if let Some(wp) = wcp.filter(|q| wcs > 0.0 && q.id != main) {
            let q = fixed(wcs / (wcs + cps) * 100.0, 3);
            let mix = if q >= 100.0 {
                json!([{ "p": wp.id, "pct": 100 }])
            } else {
                json!([{ "p": main, "pct": fixed(100.0 - q, 3) }, { "p": wp.id, "pct": q }])
            };
            gang.extra.insert("mix".into(), mix);
        }
    }
    let mut ids = StandIds {
        name: f.name.clone(),
        gang: gang.id.clone(),
        ..Default::default()
    };
    out.rooms.push(gang);
    let (n, blocks) = (p.n as f64, p.blocks);
    for k in 0..=blocks {
        let u0 = k as f64 * (n * p.w + p.aisle);
        let mut a = room(
            uid(),
            format!("{} aisle {}", f.name, k + 1),
            rect(u0, 0.0, u0 + p.aisle, p.dd),
        );
        a.extra.insert("speedMod".into(), json!(fixed(p.frac, 4)));
        a.extra.insert("rake".into(), rake(false));
        a.extra.insert("stadium".into(), json!("aisle"));
        ids.aisles.push(a.id.clone());
        out.rooms.push(a);
        out.doors.push(opening(
            uid(),
            "",
            at(u0 + 0.05, 0.0),
            at(u0 + p.aisle - 0.05, 0.0),
            json!({ "flow": 0, "oneway": 0, "wait": 0 }),
        ));
        if x.voms.contains(&k) {
            out.exits.push(opening(
                uid(),
                &format!("{tag} vom {}", k + 1),
                at(u0 + 0.05, -p.lateral),
                at(u0 + p.aisle - 0.05, -p.lateral),
                json!({ "flow": 0 }),
            ));
        }
        if x.tops.contains(&k) {
            out.exits.push(opening(
                uid(),
                &format!("{tag} top {}", k + 1),
                at(u0 + 0.05, p.dd),
                at(u0 + p.aisle - 0.05, p.dd),
                json!({ "flow": 0 }),
            ));
        }
        if k == blocks {
            break;
        }
        let b0 = u0 + p.aisle;
        let b1 = b0 + n * p.w;
        let letter = char::from_u32(65 + k as u32)
            .map(String::from)
            .unwrap_or_default();
        let mut blk = room(
            uid(),
            format!("{} block {}", f.name, letter),
            rect(b0, 0.0, b1, p.dd),
        );
        blk.usage = "Stadium: fixed seats in rows".into();
        blk.seating = Some(Seating {
            kind: "rows".into(),
            v: obj(json!({
                "basis": "NCC", "seats": null, "rows": p.rows, "perRow": p.n, "blocks": 1, "benchLen": null, "benchW": null,
                "standFactor": null, "standArea": null, "roundDown": false, "unusable": 0, "wc": 0, "comp": 0,
                "P": 1, "S": 1, "attend": attend, "seatW": p.w, "rowD": p.d, "gangways": 2, "exitMin": flow_min, "stepped": true
            })),
        });
        blk.extra.insert("rake".into(), rake(true));
        blk.extra.insert("stadium".into(), json!("block"));
        ids.blocks.push(blk.id.clone());
        out.rooms.push(blk);
        let row_ends = json!({ "flow": 0, "oneway": 0, "wait": 0, "rowEnds": true });
        out.doors.push(opening(
            uid(),
            "",
            at(b0, 0.05),
            at(b0, p.dd - 0.05),
            row_ends.clone(),
        ));
        out.doors.push(opening(
            uid(),
            "",
            at(b1, 0.05),
            at(b1, p.dd - 0.05),
            row_ends,
        ));
        // The engine also blocks half a 0.2 m cell along every obstacle face, so each seat row is drawn that much
        // thinner front and back: the walkable clearway in the model then equals the clearway entered. The front
        // row loses another 0.1 m to the wall along the front of the block, so its seats start 0.1 m further back.
        let inset = 0.1;
        for r in 0..p.rows {
            let rf = r as f64;
            out.obstacles.push(Obstacle {
                id: uid(),
                floor: floor.into(),
                pts: rect(
                    b0,
                    rf * p.d + p.clear + inset + if r > 0 { 0.0 } else { 0.1 },
                    b1,
                    (rf + 1.0) * p.d - inset,
                ),
                kind: None,
                h: Some(0.45),
                extra: obj(json!({ "z0": rf * p.riser, "seatRow": true })),
            });
        }
    }
    // the two ends of the front gangway are exits too
    if x.ends {
        out.exits.push(opening(
            uid(),
            &format!("{tag} gangway end 1"),
            at(0.0, -p.lateral + 0.05),
            at(0.0, -0.05),
            json!({ "flow": 0 }),
        ));
        out.exits.push(opening(
            uid(),
            &format!("{tag} gangway end 2"),
            at(p.l, -p.lateral + 0.05),
            at(p.l, -0.05),
            json!({ "flow": 0 }),
        ));
    }
    out.stands.push(ids.clone());
    ids
}

/* --------------------------------------------------------------------------- sketch -- */

/// The field of a stadium sketch: a guide for drawing only.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Gates {
    /// Aisle number -> exit on or off, where it was switched by hand.
    pub vom: BTreeMap<u32, bool>,
    pub top: BTreeMap<u32, bool>,
}
/// A stand drawn as its front edge a -> b (the field side of its front gangway).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchStand {
    pub id: String,
    pub name: String,
    pub a: Pt,
    pub b: Pt,
    pub flip: bool,
    pub rows: u32,
    pub n: u32,
    pub w: f64,
    pub d: f64,
    pub clear: f64,
    pub riser: f64,
    pub aisle: f64,
    pub lateral: f64,
    pub wc: u32,
    pub comp: u32,
    /// 0 = no exits at the front of the aisles, 1 = at every aisle, 2 = every 2nd, ...
    pub vom: u32,
    pub top: bool,
    pub ends: bool,
    pub gates: Gates,
}
/// The stadium sketch kept in the project under `sketch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    pub rule: String,
    pub field: Option<Field>,
    pub stands: Vec<SketchStand>,
}
impl Default for Sketch {
    fn default() -> Self {
        Sketch {
            rule: "FIFA".into(),
            field: None,
            stands: vec![],
        }
    }
}

pub fn new_sketch_stand(rule_key: &str, a: Pt, b: Pt, name: &str, id: &str) -> SketchStand {
    let r = rule_or_fifa(rule_key);
    SketchStand {
        id: id.into(),
        name: if name.is_empty() {
            "Stand".into()
        } else {
            name.into()
        },
        a,
        b,
        flip: false,
        rows: 20,
        n: r.per_two.unwrap_or(28),
        w: r.seat_w,
        d: r.row_d,
        clear: 0.4,
        riser: 0.35,
        aisle: r.aisle,
        lateral: r.lateral,
        wc: 0,
        comp: 0,
        vom: 1,
        top: false,
        ends: true,
        gates: Gates::default(),
    }
}

/// JavaScript `+v` for the values a project file can hold.
fn to_num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                0.0
            } else {
                t.parse().unwrap_or(f64::NAN)
            }
        }
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Null => 0.0,
        _ => f64::NAN,
    }
}
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
fn js_string(v: Option<&Value>, d: String) -> String {
    match v {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Number(n)) if n.as_f64() != Some(0.0) => n.as_f64().map(js_num).unwrap_or(d),
        Some(Value::Bool(true)) => "true".into(),
        _ => d,
    }
}

/// Read a sketch from a project file: keep known fields, within limits (the web app's `cleanSketch`).
pub fn clean_sketch(k: Option<&Value>) -> Option<Sketch> {
    let k = k?.as_object()?;
    let f = |v: Option<&Value>, lo: f64, hi: f64, d: f64| -> f64 {
        match v {
            None | Some(Value::Null) => d,
            Some(Value::String(s)) if s.is_empty() => d,
            Some(x) => {
                let n = to_num(x);
                if n.is_finite() {
                    n.max(lo).min(hi)
                } else {
                    d
                }
            }
        }
    };
    let pt = |q: Option<&Value>| -> Option<Pt> {
        let a = q?.as_array()?;
        if a.len() != 2 {
            return None;
        }
        let (x, y) = (to_num(&a[0]), to_num(&a[1]));
        (x.is_finite() && y.is_finite()).then_some([x, y])
    };
    let flags = |o: Option<&Value>| -> BTreeMap<u32, bool> {
        let mut r = BTreeMap::new();
        if let Some(m) = o.and_then(|v| v.as_object()) {
            for (key, v) in m.iter().take(400) {
                if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(n) = key.parse::<u32>() {
                        r.insert(n, truthy(Some(v)));
                    }
                }
            }
        }
        r
    };
    let field = k.get("field").and_then(|fv| fv.as_object()).and_then(|fv| {
        let g = |q: &str| fv.get(q).map(to_num).filter(|x| x.is_finite());
        let (x0, y0, x1, y1) = (g("x0")?, g("y0")?, g("x1")?, g("y1")?);
        Some(Field {
            x0: x0.min(x1),
            y0: y0.min(y1),
            x1: x0.max(x1),
            y1: y0.max(y1),
        })
    });
    let empty = vec![];
    let list = k.get("stands").and_then(|v| v.as_array()).unwrap_or(&empty);
    let stands = list
        .iter()
        .take(40)
        .filter(|s| s.is_object() && pt(s.get("a")).is_some() && pt(s.get("b")).is_some())
        .enumerate()
        .map(|(i, s)| {
            let gates = s.get("gates");
            SketchStand {
                id: js_string(s.get("id"), format!("s{i}"))
                    .chars()
                    .take(20)
                    .collect(),
                name: js_string(s.get("name"), format!("Stand {}", i + 1))
                    .chars()
                    .take(30)
                    .collect(),
                a: pt(s.get("a")).unwrap_or_default(),
                b: pt(s.get("b")).unwrap_or_default(),
                flip: truthy(s.get("flip")),
                rows: js_round(f(s.get("rows"), 1.0, 300.0, 20.0)) as u32,
                n: js_round(f(s.get("n"), 1.0, 200.0, 28.0)) as u32,
                w: f(s.get("w"), 0.3, 2.0, 0.5),
                d: f(s.get("d"), 0.4, 3.0, 0.8),
                clear: f(s.get("clear"), 0.2, 2.9, 0.4),
                riser: f(s.get("riser"), 0.0, 1.5, 0.35),
                aisle: f(s.get("aisle"), 0.3, 10.0, 1.2),
                lateral: f(s.get("lateral"), 0.3, 20.0, 1.2),
                wc: js_round(f(s.get("wc"), 0.0, 5000.0, 0.0)) as u32,
                comp: js_round(f(s.get("comp"), 0.0, 5000.0, 0.0)) as u32,
                vom: js_round(f(s.get("vom"), 0.0, 20.0, 1.0)) as u32,
                top: truthy(s.get("top")),
                ends: s.get("ends") != Some(&Value::Bool(false)),
                gates: Gates {
                    vom: flags(gates.and_then(|g| g.get("vom"))),
                    top: flags(gates.and_then(|g| g.get("top"))),
                },
            }
        })
        .collect();
    let rk = k
        .get("rule")
        .and_then(|v| v.as_str())
        .filter(|r| rule(r).is_some())
        .unwrap_or("FIFA");
    Some(Sketch {
        rule: rk.into(),
        field,
        stands,
    })
}

/// The sketch as the web app writes it in a project.
pub fn sketch_value(sk: &Sketch) -> Value {
    serde_json::to_value(sk).unwrap_or(Value::Null)
}
/// The sketch of a model, if it has one.
pub fn sketch_of(m: &Model) -> Option<Sketch> {
    clean_sketch(m.extra.get("sketch"))
}

fn hyp(a: f64, b: f64) -> f64 {
    a.hypot(b)
}

/// The plan of one sketched stand (sizes and checks, as `plan` gives for a generated stand).
pub fn sketch_plan(st: &SketchStand, rule_key: &str, flow_min: Option<f64>) -> Plan {
    let r = rule_or_fifa(rule_key);
    let lf = hyp(st.b[0] - st.a[0], st.b[1] - st.a[1]);
    let aisle = st.aisle.max(r.aisle);
    let bay = st.n as f64 * st.w + aisle;
    let blocks = ((lf - aisle) / bay + 1e-6).floor().max(1.0);
    let mut p = plan(&Options {
        rule: rule_key.into(),
        capacity: blocks * st.rows as f64 * st.n as f64,
        stands: 1.0,
        per_aisle: st.n as f64,
        rows: Some(st.rows as f64),
        seat_w: st.w,
        row_d: st.d,
        clear: st.clear,
        riser: st.riser,
        aisle: st.aisle,
        lateral: st.lateral,
        size_aisles: "min".into(),
        flow_min: flow_min.filter(|v| *v != 0.0).unwrap_or(FLOW_MINUTES),
        vom_every: 1.0,
        field_l: 1e6,
        field_w: 1e6,
        wc: 0.0,
        comp: 0.0,
        attend: 100.0,
        mode: "sfpe".into(),
    });
    p.lf = Some(lf);
    if p.l > lf + 0.01 {
        p.warn.push(format!(
            "Drawn {} m long, but one block with its two aisles needs {} m: draw it longer or use fewer seats between aisles.",
            to_fixed(lf, 1),
            to_fixed(p.l, 1)
        ));
    }
    p
}

/// Frame of a sketched stand: seats on the side away from the field (or the left of a -> b), unless flipped;
/// the stand is centred on the drawn length.
pub fn sketch_frame(st: &SketchStand, p: &Plan, field: Option<&Field>) -> Frame {
    let mut l = hyp(st.b[0] - st.a[0], st.b[1] - st.a[1]);
    if l == 0.0 {
        l = 1.0;
    }
    let u = [(st.b[0] - st.a[0]) / l, (st.b[1] - st.a[1]) / l];
    let mut v = [-u[1], u[0]];
    if let Some(f) = field {
        let c = [(f.x0 + f.x1) / 2.0, (f.y0 + f.y1) / 2.0];
        let m = [(st.a[0] + st.b[0]) / 2.0, (st.a[1] + st.b[1]) / 2.0];
        if (m[0] - c[0]) * v[0] + (m[1] - c[1]) * v[1] < 0.0 {
            v = [-v[0], -v[1]];
        }
    }
    if st.flip {
        v = [-v[0], -v[1]];
    }
    let off = (l - p.l) / 2.0;
    let o = [
        st.a[0] + u[0] * off + v[0] * p.lateral,
        st.a[1] + u[1] * off + v[1] * p.lateral,
    ];
    Frame {
        name: st.name.clone(),
        tag: Some(st.name.clone()),
        o,
        u,
        v,
    }
}

/// Is there an exit at the front ("vom") or back ("top") of aisle `k`?
pub fn gate_on(st: &SketchStand, top: bool, k: usize, blocks: usize) -> bool {
    let m = if top { &st.gates.top } else { &st.gates.vom };
    if let Some(v) = m.get(&(k as u32)) {
        return *v;
    }
    if top {
        st.top
    } else {
        st.vom > 0 && (k % st.vom as usize == 0 || k == blocks)
    }
}

/// Convex polygons: true when they share more than a sliver (separating-axis test with 5 cm tolerance).
pub fn overlap(a: &[Pt], b: &[Pt]) -> bool {
    for p in [a, b] {
        for i in 0..p.len() {
            let (q, r) = (p[i], p[(i + 1) % p.len()]);
            let n = [q[1] - r[1], r[0] - q[0]];
            let mut l = hyp(n[0], n[1]);
            if l == 0.0 {
                l = 1.0;
            }
            let pr = |poly: &[Pt]| {
                poly.iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
                        let s = (t[0] * n[0] + t[1] * n[1]) / l;
                        (lo.min(s), hi.max(s))
                    })
            };
            let (pa, pb) = (pr(a), pr(b));
            if pa.1 <= pb.0 + 0.05 || pb.1 <= pa.0 + 0.05 {
                return false;
            }
        }
    }
    true
}

/// One stand of the sketch, worked out.
#[derive(Debug, Clone)]
pub struct StandSummary {
    /// Index into the sketch's stands.
    pub ix: usize,
    pub p: Plan,
    pub f: Frame,
    pub voms: Vec<usize>,
    pub tops: Vec<usize>,
    pub exits: usize,
    /// Footprint: front gangway and seating.
    pub poly: Vec<Pt>,
}
/// Everything the sketch tab shows: per stand its plan, frame, footprint and exits; totals; warnings.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub stands: Vec<StandSummary>,
    pub seats: u64,
    pub wc: u64,
    pub comp: u64,
    pub exits: usize,
    pub warn: Vec<String>,
}

pub fn sketch_summary(sk: &Sketch, flow_min: Option<f64>) -> Summary {
    let mut out = Summary::default();
    for (ix, st) in sk.stands.iter().enumerate() {
        let p = sketch_plan(st, &sk.rule, flow_min);
        let f = sketch_frame(st, &p, sk.field.as_ref());
        let voms: Vec<usize> = (0..=p.blocks)
            .filter(|k| gate_on(st, false, *k, p.blocks))
            .collect();
        let tops: Vec<usize> = (0..=p.blocks)
            .filter(|k| gate_on(st, true, *k, p.blocks))
            .collect();
        let exits = voms.len() + tops.len() + if st.ends { 2 } else { 0 };
        let poly = f.rect(0.0, -p.lateral, p.l, p.dd);
        out.seats += p.seats;
        out.wc += st.wc as u64;
        out.comp += st.comp as u64;
        out.exits += exits;
        if exits == 0 {
            out.warn.push(format!(
                "{} has no exits: add gates with the Gate tool or tick exits in its properties.",
                st.name
            ));
        }
        for t in &p.warn {
            out.warn.push(format!("{}: {}", st.name, t));
        }
        out.stands.push(StandSummary {
            ix,
            p,
            f,
            voms,
            tops,
            exits,
            poly,
        });
    }
    let s = &out.stands;
    let mut more = vec![];
    for i in 0..s.len() {
        for j in i + 1..s.len() {
            if overlap(&s[i].poly, &s[j].poly) {
                more.push(format!(
                    "{} overlaps {}.",
                    sk.stands[s[i].ix].name, sk.stands[s[j].ix].name
                ));
            }
        }
    }
    if let Some(f) = &sk.field {
        let fp = [[f.x0, f.y0], [f.x1, f.y0], [f.x1, f.y1], [f.x0, f.y1]];
        for t in s {
            if overlap(&t.poly, &fp) {
                more.push(format!("{} runs onto the field.", sk.stands[t.ix].name));
            }
        }
    }
    out.warn.extend(more);
    out
}

/// Rooms, doors, exits and seat rows for the whole sketch (stands are not joined to each other).
pub fn sketch_geometry(
    sk: &Sketch,
    uid: &mut dyn FnMut() -> String,
    floor: &str,
    profiles: &[Profile],
    attend: f64,
    flow_min: Option<f64>,
) -> (Built, Summary) {
    let mut out = Built::default();
    let sm = sketch_summary(sk, flow_min);
    for s in &sm.stands {
        let st = &sk.stands[s.ix];
        let x = StandExtras {
            wc: st.wc,
            comp: st.comp,
            attend,
            flow_min: flow_min.unwrap_or(0.0),
            voms: s.voms.clone(),
            tops: s.tops.clone(),
            ends: st.ends,
        };
        stand(&s.f, &s.p, &x, uid, floor, profiles, &mut out);
    }
    (out, sm)
}

/* -------------------------------------------------------------------- rake and seats -- */

struct Rake {
    o: Pt,
    v: Pt,
    d: f64,
    r: f64,
    c: f64,
    z0: f64,
    step: bool,
}
fn rake_of(room: &Room) -> Option<Rake> {
    let k = room.extra.get("rake")?.as_object()?;
    let pt = |key: &str| -> Option<Pt> {
        let a = k.get(key)?.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
    };
    let n = |key: &str| k.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0);
    let d = n("d");
    if !(d > 0.0) {
        return None;
    }
    Some(Rake {
        o: pt("o")?,
        v: pt("v")?,
        d,
        r: n("r"),
        c: n("c"),
        z0: n("z0"),
        step: k.get("step").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}
/// Does the room have a rake (a raked aisle or seat block)?
pub fn has_rake(room: &Room) -> bool {
    rake_of(room).is_some()
}

/// Height of the rake at a point of a raked room (0 for other rooms).
pub fn rake_z(room: &Room, x: f64, y: f64) -> f64 {
    let Some(k) = rake_of(room) else { return 0.0 };
    let v = (x - k.o[0]) * k.v[0] + (y - k.o[1]) * k.v[1];
    if v <= 0.0 {
        return k.z0;
    }
    k.z0 + if k.step {
        (v / k.d + 1e-6).floor() * k.r
    } else {
        v / k.d * k.r
    }
}

/// Is the room a seat block (people start at seats)?
pub fn is_seat_block(r: &Room) -> bool {
    r.extra.get("stadium").and_then(|v| v.as_str()) == Some("block")
        || r.extra
            .get("seatXY")
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty())
}

/// One start position per person: in the clearway in front of each seat of every seat block, in room order, so it
/// lines up with the engine's allocation (person k of the run). Fewer people than seats (attendance below 100%)
/// take a random set of seats. People of other rooms get `None`, which leaves the engine's own placement.
/// `rnd` gives numbers in 0..1.
pub fn seat_positions(
    rooms: &[Room],
    loads: &[u32],
    floor_index: &dyn Fn(&str) -> usize,
    rnd: &mut dyn FnMut() -> f64,
) -> Vec<Option<[f64; 3]>> {
    let mut out = vec![];
    for (ri, r) in rooms.iter().enumerate() {
        let l = loads.get(ri).copied().unwrap_or(0) as usize;
        let fi = floor_index(&r.floor) as f64;
        let mut take = |mut seats: Vec<[f64; 3]>, out: &mut Vec<Option<[f64; 3]>>| {
            if l < seats.len() {
                let mut i = seats.len() - 1;
                while i > 0 {
                    let j = ((rnd() * (i as f64 + 1.0)) as usize).min(i);
                    seats.swap(i, j);
                    i -= 1;
                }
            }
            for i in 0..l {
                out.push(seats.get(i).copied());
            }
        };
        // a room imported from a model carries its real seat positions
        if let Some(xy) = r
            .extra
            .get("seatXY")
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
        {
            let list = xy
                .iter()
                .map(|p| {
                    [
                        p.get(0).and_then(|v| v.as_f64()).unwrap_or(0.0),
                        p.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0),
                        fi,
                    ]
                })
                .collect();
            take(list, &mut out);
            continue;
        }
        let k = rake_of(r);
        let q = r.seating.as_ref();
        let num = |key: &str| {
            q.and_then(|s| s.v.get(key))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
        };
        let (per_row, rows) = (num("perRow"), num("rows"));
        let block = r.extra.get("stadium").and_then(|v| v.as_str()) == Some("block");
        let (true, Some(k), true) = (block, k, per_row > 0.0 && rows > 0.0) else {
            for _ in 0..l {
                out.push(None);
            }
            continue;
        };
        let (ux, uy) = (-k.v[1], k.v[0]);
        let (mut u0, mut u1) = (f64::INFINITY, f64::NEG_INFINITY);
        for pt in &r.pts {
            let uu = (pt[0] - k.o[0]) * ux + (pt[1] - k.o[1]) * uy;
            u0 = u0.min(uu);
            u1 = u1.max(uu);
        }
        let n = js_round(per_row) as usize;
        let w = (u1 - u0) / n as f64;
        let c = if k.c > 0.0 { k.c } else { 0.4 };
        let mut seats = Vec::with_capacity(n * rows as usize);
        let mut row = 0.0;
        while row < rows {
            for j in 0..n {
                let uu = u0 + (j as f64 + 0.5) * w;
                let vv = row * k.d + c / 2.0 + if row > 0.0 { 0.0 } else { 0.05 };
                seats.push([
                    k.o[0] + ux * uu + k.v[0] * vv,
                    k.o[1] + uy * uu + k.v[1] * vv,
                    fi,
                ]);
            }
            row += 1.0;
        }
        take(seats, &mut out);
    }
    out
}

/* ---------------------------------------------------------------- into the model -- */

/// The web app's "Wheelchair user" profile preset.
fn wheelchair_profile(id: String) -> Profile {
    Profile {
        id,
        name: "Wheelchair user".into(),
        speed: 0.75,
        extra: obj(json!({
            "figure": "wheelchair", "color": "#c2352b", "vary": 15, "dist": "normal", "diameter": 0.75, "preMin": 0, "preMax": 0,
            "escalator": "stand", "lift": "always", "stairs": "none", "priority": 1
        })),
    }
}
fn replace(m: &mut Model, g: Built, wheelchairs: bool, mode: &str) {
    let _ = wheelchairs;
    m.rooms = g.rooms;
    m.doors = g.doors;
    m.exits = g.exits;
    m.obstacles = g.obstacles;
    m.links = vec![];
    for k in ["regions", "elevators", "views"] {
        m.extra.insert(k.into(), json!([]));
    }
    m.params.mode = mode.into();
    m.params.extra.insert("maxCells".into(), json!(1200000));
    m.params.extra.insert("sfpeLine".into(), json!(true));
}
fn add_wheelchair_profile(m: &mut Model, wc: u64) {
    if wc > 0 && !m.profiles.iter().any(is_wheelchair) {
        let id = format!("p{}w", m.profiles.len() + 1);
        m.profiles.push(wheelchair_profile(id));
    }
}
fn plural(n: usize) -> &'static str {
    if n > 1 {
        "s"
    } else {
        ""
    }
}

/// Replace the model with a generated stadium on the lowest floor (the web app's "Generate").
pub fn build_generated(m: &mut Model, o: &Options, uid: &mut dyn FnMut() -> String) -> Plan {
    let p = plan(o);
    let fid = m.floors.first().map(|f| f.id.clone()).unwrap_or_default();
    add_wheelchair_profile(m, or(o.wc, 0.0).max(0.0) as u64);
    let g = geometry(&p, o, uid, &fid, &m.profiles);
    replace(
        m,
        g,
        false,
        if o.mode == "steering" {
            "steering"
        } else {
            "sfpe"
        },
    );
    m.name = format!(
        "Stadium: {} seats, {} stand{}",
        thousands(p.seats),
        p.s,
        plural(p.s)
    );
    p
}

/// Replace the model with the stadium sketch, on the lowest floor (the web app's "Build the model").
/// The sketch stays in the project.
pub fn build_from_sketch(m: &mut Model, sk: &Sketch, uid: &mut dyn FnMut() -> String) -> Summary {
    let fid = m.floors.first().map(|f| f.id.clone()).unwrap_or_default();
    add_wheelchair_profile(m, sk.stands.iter().map(|t| t.wc as u64).sum());
    let (g, sm) = sketch_geometry(sk, uid, &fid, &m.profiles, 100.0, None);
    replace(m, g, false, "sfpe");
    m.extra.insert("sketch".into(), sketch_value(sk));
    m.name = format!(
        "Stadium sketch: {} seats, {} stand{}",
        thousands(sm.seats),
        sm.stands.len(),
        plural(sm.stands.len())
    );
    sm
}

/// The sketch tab's worked example: the generator's default field with a stand on each side.
pub fn example_sketch(rule_key: &str) -> Sketch {
    let d = defaults(rule_key);
    let (hl, hw) = (d.field_l / 2.0, d.field_w / 2.0);
    let mut sk = Sketch {
        rule: d.rule.clone(),
        field: Some(Field {
            x0: -hl,
            y0: -hw,
            x1: hl,
            y1: hw,
        }),
        stands: vec![],
    };
    let mut mk = |id: &str, a: Pt, b: Pt, name: &str, wc: u32, rows: u32| {
        let mut t = new_sketch_stand(&d.rule, a, b, name, id);
        t.wc = wc;
        t.comp = wc;
        t.rows = rows;
        sk.stands.push(t);
    };
    mk("s1", [-hl, -hw], [hl, -hw], "North stand", 5, 20);
    mk("s2", [hl, hw], [-hl, hw], "South stand", 5, 20);
    mk("s3", [hl, -hw], [hl, hw], "East stand", 0, 15);
    mk("s4", [-hl, hw], [-hl, -hw], "West stand", 0, 15);
    sk
}

/// Name a new stand after the side of the field it is on (up the screen is north).
pub fn stand_name(sk: &Sketch, a: Pt, b: Pt) -> String {
    let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut base = "Stand";
    if let Some(f) = &sk.field {
        let (cx, cy) = ((f.x0 + f.x1) / 2.0, (f.y0 + f.y1) / 2.0);
        let dx = (m[0] - cx) / (f.x1 - f.x0).max(1.0);
        let dy = (m[1] - cy) / (f.y1 - f.y0).max(1.0);
        base = if dx.abs() > dy.abs() {
            if dx > 0.0 {
                "East"
            } else {
                "West"
            }
        } else if dy > 0.0 {
            "South"
        } else {
            "North"
        };
    }
    let mut name = format!("{base} stand");
    let mut i = 2;
    while sk.stands.iter().any(|t| t.name == name) {
        name = format!("{base} stand {i}");
        i += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn to_fixed_as_javascript() {
        assert_eq!(to_fixed(0.03125, 4), "0.0313"); // an exact half goes up
        assert_eq!(to_fixed(1.005, 2), "1.00"); // 1.005 is stored just under
        assert_eq!(to_fixed(-0.00001, 4), "0.0000");
        assert_eq!(to_fixed(99.99996, 4), "100.0000");
        assert_eq!(to_fixed(-2.5, 0), "-3");
        assert_eq!(thousands(10120), "10,120");
        assert_eq!(js_round(-2.5), -2.0);
    }
    #[test]
    fn default_plan() {
        let p = plan(&defaults("FIFA"));
        assert_eq!((p.s, p.n), (2, 28));
        assert!(p.seats >= 10000);
        assert_eq!(p.seats, (p.blocks * p.rows * p.n * p.s) as u64);
    }
}
