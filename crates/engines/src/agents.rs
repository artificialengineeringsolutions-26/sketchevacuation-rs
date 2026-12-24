//! Agent engines: SFPE mode and steering mode, a line-by-line port of the web app's engine.js
//! (`buildModel` and `createSim`). Same grid, same cost fields, same random sequence (mulberry32),
//! same 32-bit storage of positions and fields, and JavaScript's rounding rules, so that a run gives the
//! same people out at the same times as the web app.
//!
//! Not ported yet: lifts (a model with lifts is refused with a message).

use es_core::{loads, Model, Pt};
use serde_json::Value;

// ------------------------------------------------------------------ constants (engine.js) --
const K_LEVEL: f64 = 1.4;
const A_SFPE: f64 = 0.266;
const D_FREE: f64 = 0.54;
const F_NORM: f64 = 1.0 - A_SFPE * D_FREE;
const BODY: f64 = 0.2279;
const SENSE: f64 = 0.9;
const STEER_PASSES: usize = 4;
const SIDE_STEPS: [f64; 4] = [0.79, -0.79, 1.57, -1.57];
const MIN_SQUEEZE: f64 = 0.7;
const COMFORT: f64 = 0.08;
const HEADWAY_T: f64 = 1.1;
const PERSIST_T: f64 = 1.0;
const ACCEL_T: f64 = 1.1;
const SQUEEZE: f64 = 0.7;
const SQUEEZE_T: f64 = 0.5;
const OPEN_HALF: f64 = 0.45;
const LANE_W: f64 = 0.55;
const LANE_GAP: f64 = 0.42;
const K_TABLE: [(f64, f64); 6] = [
    (0.0, 1.4),
    (6.5 / 13.0, 1.23),
    (6.5 / 12.0, 1.16),
    (7.0 / 11.0, 1.08),
    (7.5 / 10.0, 1.00),
    (1.5, 0.034),
];
const INF: f32 = f32::INFINITY;
const SQRT2: f64 = std::f64::consts::SQRT_2;
const PI: f64 = std::f64::consts::PI;

// --------------------------------------------------------- JavaScript arithmetic helpers --
/// V8's Math.hypot (scaled sum with Kahan compensation), so results match the web app to the bit.
pub fn hypot(a: f64, b: f64) -> f64 {
    let (a, b) = (a.abs(), b.abs());
    let max = a.max(b);
    if max == 0.0 {
        return 0.0;
    }
    if max.is_infinite() {
        return f64::INFINITY;
    }
    let mut sum = 0.0f64;
    let mut comp = 0.0f64;
    for v in [a, b] {
        let n = v / max;
        let summand = n * n - comp;
        let prelim = sum + summand;
        comp = (prelim - sum) - summand;
        sum = prelim;
    }
    sum.sqrt() * max
}
/// JavaScript Math.round: halves go up.
fn jround(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn f32r(x: f64) -> f64 {
    x as f32 as f64
}

struct Rng(u32);
impl Rng {
    /// mulberry32, as engine.js `rng`.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

fn k_for_slope(slope: f64) -> f64 {
    let s = slope.max(0.0);
    for i in 1..K_TABLE.len() {
        if s <= K_TABLE[i].0 {
            let (s0, k0) = K_TABLE[i - 1];
            let (s1, k1) = K_TABLE[i];
            return k0 + (k1 - k0) * (s - s0) / (s1 - s0);
        }
    }
    K_TABLE[K_TABLE.len() - 1].1
}
fn density_fraction(d: f64, min_frac: f64) -> f64 {
    let f = (1.0 - A_SFPE * d) / F_NORM;
    if f > 1.0 {
        1.0
    } else if f < min_frac {
        min_frac
    } else {
        f
    }
}
fn specific_flow(d: f64, k: f64) -> f64 {
    let d = if d < 1.9 {
        1.9
    } else if d > 3.0 {
        3.0
    } else {
        d
    };
    k * d * (1.0 - A_SFPE * d)
}
fn poly_area(p: &[Pt]) -> f64 {
    let n = p.len();
    let mut s = 0.0;
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        s += a[0] * b[1] - b[0] * a[1];
    }
    s.abs() / 2.0
}
fn poly_perimeter(p: &[Pt]) -> f64 {
    let n = p.len();
    let mut s = 0.0;
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        s += hypot(b[0] - a[0], b[1] - a[1]);
    }
    s
}
fn point_in_poly(x: f64, y: f64, p: &[Pt]) -> bool {
    let mut inside = false;
    let n = p.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let a = p[i];
        let b = p[j];
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ------------------------------------------------------------------- reading the model JSON --
fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| {
        x.as_f64()
            .or_else(|| x.as_bool().map(|b| if b { 1.0 } else { 0.0 }))
    })
}
fn pos(v: &Value, k: &str, d: f64) -> f64 {
    num(v, k).filter(|x| *x > 0.0).unwrap_or(d)
}
fn int(v: &Value, k: &str) -> i32 {
    num(v, k).map(|x| x as i32).unwrap_or(0)
}
fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}
fn pt(v: &Value, k: &str) -> Pt {
    let a = &v[k];
    [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0)]
}
fn pts(v: &Value) -> Vec<Pt> {
    v["pts"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|q| [q[0].as_f64().unwrap_or(0.0), q[1].as_f64().unwrap_or(0.0)])
                .collect()
        })
        .unwrap_or_default()
}
fn arr<'a>(m: &'a Value, k: &str) -> Vec<&'a Value> {
    m[k].as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

// ------------------------------------------------------------------------------- the model --
#[derive(Clone, Debug)]
pub struct Opening {
    pub name: String,
    pub floor: usize,
    pub a: Pt,
    pub b: Pt,
    pub width: f64,
    eff: f64,
    flow_override: f64,
    oneway: i32,
    oneway0: i32,
    closed: bool,
    /// per profile: may pass (empty = everyone)
    acc_mask: Vec<u8>,
    /// every crossing, including people shuffling back and forth (count is people)
    pub cross: u32,
    wait: f64,
    row_ends: bool,
    tokens: f64,
    pub count: u32,
    pub first: f64,
    pub last: f64,
    pub peak: u32,
    px: f64,
    py: f64,
    room_a: i32,
    room_b: i32,
}

#[derive(Clone, Debug)]
struct LinkDoor {
    eff: f64,
    tokens: f64,
    count: u32,
    first: f64,
    last: f64,
}

impl LinkM {
    /// For the exit-width report: people carried, first and last time through either end, the SFPE k of the
    /// slope and whether it is a ramp. None for a moving stair or walkway, or one nobody used.
    pub fn use_for_need(&self) -> Option<(u32, f64, f64, f64, bool)> {
        if self.speed_const > 0.0 {
            return None;
        }
        let n = self.count_down + self.count_up;
        if n == 0 {
            return None;
        }
        let f = |v: f64| if v < 0.0 { 1e9 } else { v };
        let first = f(self.top.first).min(f(self.bottom.first)).max(0.0);
        Some((
            n,
            first,
            self.top.last.max(self.bottom.last),
            self.k,
            self.kind == "ramp",
        ))
    }
}

#[derive(Clone, Debug)]
pub struct LinkM {
    pub name: String,
    kind: String,
    pub fa: usize,
    pub fb: usize,
    pub width: f64,
    pub a: Pt,
    pub b: Pt,
    pub length: f64,
    pub rise: f64,
    lane_scale: f64,
    pub frac: f64,
    speed_const: f64,
    speed_mod: f64,
    oneway: i32,
    capacity: f64,
    lanes: usize,
    k: f64,
    area: f64,
    bottom: LinkDoor,
    top: LinkDoor,
    ux: f64,
    uy: f64,
    bot_seg: (Pt, Pt),
    top_seg: (Pt, Pt),
    occ: i32,
    pub peak: i32,
    pub count_up: u32,
    pub count_down: u32,
    room_bottom: i32,
    room_top: i32,
    in_tok: Option<[f64; 2]>,
    n_up: i32,
    n_down: i32,
}

#[derive(Clone, Debug)]
pub struct RoomM {
    pub name: String,
    pub floor: usize,
    pub pts: Vec<Pt>,
    area: f64,
    perim: f64,
    speed_mod: f64,
    profile: String,
    mix: Vec<(String, f64)>,
    pub load: u32,
}

#[derive(Clone, Debug)]
pub struct RegionM {
    pub name: String,
    pub floor: usize,
    pub pts: Vec<Pt>,
    area: f64,
    pub series: Vec<f64>,
    pub peak: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum FRef {
    Exit(usize, usize),
    Elev(usize, usize, usize),
    /// a field made during the run (a room to reach, a person to fetch)
    Dyn(usize),
}
// ------------------------------------------------ optional features (engine.js opts.ext) --
/// One step of a behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StepKind {
    #[default]
    Exit,
    Exits,
    Room,
    Wait,
    Stay,
    Remove,
    /// go to a point (floor, x, y) and carry on once within r of it
    Point,
    /// wait until the clock reaches s
    Until,
    /// switch to behaviour `to`
    Beh,
    /// change to profile `to`
    Profile,
    /// set the walking speed: v (m/s) or mul (times the person's own)
    Speed,
    /// go back to what was interrupted by a trigger
    Resume,
    /// join one of `queues`
    Queue,
    /// take the nearest free place of `set`
    Seat,
    Unseat,
    /// an unknown step, skipped
    Skip,
}
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub t: StepKind,
    pub s: f64,
    pub room: i32,
    pub exits: Vec<usize>,
    mask: Vec<u8>,
    pub floor: usize,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub to: i32,
    pub v: f64,
    pub mul: f64,
    pub queues: Vec<usize>,
    pub set: String,
    to_id: String,
}
/// A spot that can pull people off what they are doing (engine.js triggers).
#[derive(Clone, Debug, Default)]
pub struct Trigger {
    pub floor: usize,
    pub x: f64,
    pub y: f64,
    /// 0 within r and in sight, 1 same room, 2 listed rooms, 3 everyone
    pub aware: u8,
    pub r: f64,
    pub rooms: Option<Vec<usize>>,
    room_mask: Vec<u8>,
    pub from: f64,
    pub until: f64,
    pub influence: f64,
    pub delay: f64,
    pub rank: i32,
    pub profiles: Option<Vec<usize>>,
    prof_mask: Vec<u8>,
    pub beh: i32,
    pub remain: bool,
    room: i32,
    pub used: u32,
}
/// A queue: service points (x, y, service time) and the line people wait along, front first.
#[derive(Clone, Debug, Default)]
pub struct QueueDef {
    pub floor: usize,
    pub path: Vec<Pt>,
    pub services: Vec<(f64, f64, f64)>,
    pub spacing: f64,
}
#[derive(Clone, Debug, Default)]
pub struct QueueState {
    line: Vec<usize>,
    svc: Vec<(i64, f64)>,
    pub served: u32,
    pub wait_sum: f64,
    pub wait_max: f64,
    pub peak: usize,
    pub lost: u32,
}
/// A place one person can hold.
#[derive(Clone, Debug, Default)]
pub struct Target {
    pub floor: usize,
    pub x: f64,
    pub y: f64,
    pub set: String,
    /// places with a higher priority fill first
    pub prio: f64,
}
/// A door or exit on a timetable: (time, state) with 0 closed, 1 open, 2 one way, 3 one way reversed.
#[derive(Clone, Debug, Default)]
pub struct DoorState {
    pub exit: bool,
    pub ix: usize,
    pub sched: Vec<(f64, u8)>,
    k: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Behaviour {
    pub id: String,
    pub steps: Vec<Step>,
}
/// A smoke device from an FDS run, already placed in the model: q is 0 visibility, 1 CO, 2 CO2, 3 O2.
#[derive(Clone, Debug)]
pub struct SmokeDev {
    pub x: f64,
    pub y: f64,
    pub floor: usize,
    pub q: u8,
    pub v: Vec<f64>,
}
#[derive(Clone, Debug)]
pub struct Smoke {
    pub dev: Vec<SmokeDev>,
    pub times: Vec<f64>,
    /// (visibility where slowing starts, visibility where the minimum is reached, minimum speed)
    pub slow: Option<(f64, f64, f64)>,
    /// the oxygen limit, %
    pub fed: Option<f64>,
}
#[derive(Clone, Debug)]
pub struct Arrival {
    pub first: usize,
    pub count: usize,
    pub rate: f64,
    pub from: f64,
}
/// Behaviours, assisted evacuation, alarms, arrivals, smoke and counterflow; all off by default.
#[derive(Clone, Debug, Default)]
pub struct Ext {
    pub behaviours: Vec<Behaviour>,
    pub assist_to: i32,
    pub alarm: Option<Vec<f64>>,
    pub spread: f64,
    pub arrivals: Vec<Arrival>,
    pub smoke: Option<Smoke>,
    pub counterflow: bool,
    pub triggers: Vec<Trigger>,
    pub queues: Vec<QueueDef>,
    pub targets: Vec<Target>,
    pub door_states: Vec<DoorState>,
    /// doors only some profiles may use: (door, the profiles allowed)
    pub door_accept: Vec<(usize, Vec<usize>)>,
}

#[derive(Clone, Debug, PartialEq)]
enum LiftState {
    Idle,
    Move,
    Open,
    Close,
}

#[derive(Clone, Debug)]
pub struct Lift {
    pub name: String,
    a: Pt,
    b: Pt,
    pub served: Vec<usize>,
    pub discharge: usize,
    capacity: usize,
    speed: f64,
    open_delay: f64,
    close_delay: f64,
    queue: Vec<std::collections::VecDeque<usize>>,
    riders: Vec<usize>,
    at: usize,
    state: LiftState,
    timer: f64,
    target: i64,
    pub count: u32,
    pub trips: u32,
    pub peak: usize,
}

struct ElevField {
    per: Vec<Option<Vec<f32>>>,
    exit_after: f64,
}

pub struct Grid {
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    pub n: usize,
    pub total: usize,
    pub floors: usize,
    pub w: f64,
    pub h: f64,
    pub floor_z: Vec<f64>,
    ref_speed: f64,
    bl: f64,
    /// walkable and reachable
    pub walk: Vec<u8>,
    pub raw: Vec<u8>,
    pub room_at: Vec<i16>,
    door_at: Vec<i16>,
    exit_at: Vec<i16>,
    port_at: Vec<i16>,
    elev_at: Vec<i16>,
    wd: Vec<f32>,
    pub lifts: Vec<Lift>,
    elev_cells: Vec<Vec<Vec<usize>>>,
    /// [class][lift]
    elev_fields: Vec<Vec<ElevField>>,
    pub rooms: Vec<RoomM>,
    pub doors: Vec<Opening>,
    pub exits: Vec<Opening>,
    pub links: Vec<LinkM>,
    pub regions: Vec<RegionM>,
    room_cells: Vec<Vec<usize>>,
    port_cells: Vec<(Vec<usize>, Vec<usize>)>,
    /// [class][exit] cost field
    fields: Vec<Vec<Vec<f32>>>,
    best_by_class: Vec<Vec<f32>>,
    classes: usize,
    pub warnings: Vec<String>,
    pub sfpe: bool,
    params: Value,
    step_cost: Vec<f32>,
    no_step: Vec<bool>,
}

struct Heap {
    k: Vec<f64>,
    v: Vec<usize>,
}
impl Heap {
    fn push(&mut self, key: f64, val: usize) {
        let mut i = self.k.len();
        self.k.push(key);
        self.v.push(val);
        while i > 0 {
            let p = (i - 1) >> 1;
            if self.k[p] <= key {
                break;
            }
            self.k[i] = self.k[p];
            self.v[i] = self.v[p];
            i = p;
        }
        self.k[i] = key;
        self.v[i] = val;
    }
    fn pop(&mut self) -> usize {
        let t = self.v[0];
        let k = self.k.pop().unwrap();
        let v = self.v.pop().unwrap();
        let len = self.k.len();
        if len > 0 {
            let mut i = 0;
            loop {
                let mut l = 2 * i + 1;
                if l >= len {
                    break;
                }
                if l + 1 < len && self.k[l + 1] < self.k[l] {
                    l += 1;
                }
                if self.k[l] >= k {
                    break;
                }
                self.k[i] = self.k[l];
                self.v[i] = self.v[l];
                i = l;
            }
            self.k[i] = k;
            self.v[i] = v;
        }
        t
    }
}

struct FieldIn<'a> {
    total: usize,
    n: usize,
    nx: usize,
    ny: usize,
    walk: &'a [u8],
    step_cost: &'a [f32],
    nb: &'a [(i64, i64, f64); 8],
    port_at: &'a [i16],
    links: &'a [LinkM],
    port_cells: &'a [(Vec<usize>, Vec<usize>)],
    ref_speed: f64,
    block: Option<&'a [u8]>,
}
fn link_cost_of(l: &LinkM, ref_speed: f64) -> f64 {
    if (l.kind == "escalator" || l.kind == "walkway") && l.speed_const > 0.0 {
        return l.length / l.speed_const.max(0.1);
    }
    l.length / (ref_speed * l.frac * l.speed_mod).max(0.1)
}
/// Dijkstra across every floor, crossing stairs and ramps as portals (engine.js `field`).
fn dijkstra(seeds: &[usize], ban: Option<&Vec<bool>>, fi: &FieldIn) -> Vec<f32> {
    let blk = fi.block;
    let (total, n, nx, ny, walk, step_cost, nb, port_at, links, port_cells) = (
        fi.total,
        fi.n,
        fi.nx,
        fi.ny,
        fi.walk,
        fi.step_cost,
        fi.nb,
        fi.port_at,
        fi.links,
        fi.port_cells,
    );
    let mut d = vec![INF; total];
    let mut hp = Heap {
        k: vec![],
        v: vec![],
    };
    for &g in seeds {
        if walk[g] != 0 {
            d[g] = 0.0;
            hp.push(0.0, g);
        }
    }
    while !hp.k.is_empty() {
        let k0 = hp.k[0];
        let g = hp.pop();
        if k0 > d[g] as f64 {
            continue;
        }
        // cells of closed doors: reached, never passed through
        if let Some(b) = blk {
            if b[g] != 0 && k0 > 0.0 {
                continue;
            }
        }
        let f = g / n;
        let c = g - f * n;
        let i = (c % nx) as i64;
        let j = ((c - c % nx) / nx) as i64;
        let base = f * n;
        for (q, &(di, dj, step)) in nb.iter().enumerate() {
            let (ii, jj) = (i + di, j + dj);
            if ii < 0 || jj < 0 || ii >= nx as i64 || jj >= ny as i64 {
                continue;
            }
            let dd = base + jj as usize * nx + ii as usize;
            if walk[dd] == 0 {
                continue;
            }
            if q > 3
                && (walk[(g as i64 + di) as usize] == 0
                    || walk[(g as i64 + dj * nx as i64) as usize] == 0)
            {
                continue;
            }
            let nd = f32r(d[g] as f64 + step * step_cost[dd] as f64);
            if nd < d[dd] as f64 {
                d[dd] = nd as f32;
                hp.push(nd, dd);
            }
        }
        let p = port_at[g];
        if p != 0 {
            let li = p.unsigned_abs() as usize - 1;
            let at_bottom = p > 0;
            if ban.is_some_and(|b| b[li]) {
                continue;
            }
            let l = &links[li];
            let allowed = if at_bottom {
                l.oneway <= 0
            } else {
                l.oneway >= 0
            };
            if allowed {
                let cost = f32r(d[g] as f64 + link_cost_of(l, fi.ref_speed));
                let other = if at_bottom {
                    &port_cells[li].1
                } else {
                    &port_cells[li].0
                };
                for &q2 in other {
                    if cost < d[q2] as f64 {
                        d[q2] = cost as f32;
                        hp.push(cost, q2);
                    }
                }
            }
        }
    }
    d
}
impl Grid {
    /// A cost field to any set of cells, for class 0 (any route) or 1 (step-free).
    #[allow(dead_code)]
    fn field(&self, seeds: &[usize], cls: usize) -> Vec<f32> {
        self.field_b(seeds, cls, None)
    }
    /// The same, with the cells of closed doors blocked.
    fn field_b(&self, seeds: &[usize], cls: usize, block: Option<&[u8]>) -> Vec<f32> {
        let dg = self.cell * SQRT2;
        let c = self.cell;
        let nb: [(i64, i64, f64); 8] = [
            (1, 0, c),
            (-1, 0, c),
            (0, 1, c),
            (0, -1, c),
            (1, 1, dg),
            (1, -1, dg),
            (-1, 1, dg),
            (-1, -1, dg),
        ];
        let ban = if cls == 1 && self.classes > 1 {
            Some(&self.no_step)
        } else {
            None
        };
        dijkstra(
            seeds,
            ban,
            &FieldIn {
                total: self.total,
                n: self.n,
                nx: self.nx,
                ny: self.ny,
                walk: &self.raw,
                step_cost: &self.step_cost,
                nb: &nb,
                port_at: &self.port_at,
                links: &self.links,
                port_cells: &self.port_cells,
                ref_speed: self.ref_speed,
                block,
            },
        )
    }
}

pub fn build(m: &Model) -> Result<Grid, String> {
    let mv = serde_json::to_value(m).map_err(|e| e.to_string())?;
    build_value(&mv, m)
}

fn build_value(mv: &Value, m: &Model) -> Result<Grid, String> {
    let params = mv["params"].clone();
    let mut warnings = vec![];
    let rooms_v = arr(mv, "rooms");
    let exits_v = arr(mv, "exits");
    if rooms_v.is_empty() {
        return Err("Draw at least one room first.".into());
    }
    if exits_v.is_empty() {
        return Err("Add at least one exit. People need somewhere to leave.".into());
    }
    let floors_v = arr(mv, "floors");
    let nf = floors_v.len();
    let fid: Vec<String> = floors_v.iter().map(|f| st(f, "id").to_string()).collect();
    let floor_z: Vec<f64> = floors_v
        .iter()
        .map(|f| num(f, "z").unwrap_or(0.0))
        .collect();
    let fi = |id: &str| fid.iter().position(|q| q == id).unwrap_or(0);
    let doors_v = arr(mv, "doors");
    let obst_v = arr(mv, "obstacles");
    let links_v = arr(mv, "links");

    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut grow = |p: Pt| {
        if p[0] < x0 {
            x0 = p[0]
        }
        if p[0] > x1 {
            x1 = p[0]
        }
        if p[1] < y0 {
            y0 = p[1]
        }
        if p[1] > y1 {
            y1 = p[1]
        }
    };
    for r in &rooms_v {
        pts(r).into_iter().for_each(&mut grow);
    }
    for o in &obst_v {
        pts(o).into_iter().for_each(&mut grow);
    }
    for s in doors_v.iter().chain(exits_v.iter()) {
        grow(pt(s, "a"));
        grow(pt(s, "b"));
    }
    for l in &links_v {
        grow(pt(l, "a"));
        grow(pt(l, "b"));
    }
    let elev_v = arr(mv, "elevators");
    for e in &elev_v {
        grow(pt(e, "a"));
        grow(pt(e, "b"));
    }
    let pad = 1.2;
    x0 -= pad;
    y0 -= pad;
    x1 += pad;
    y1 += pad;
    let (w, h) = (x1 - x0, y1 - y0);
    let mut cell = 0.2f64;
    let max_cells = (num(&params, "maxCells").unwrap_or(0.0).max(330000.0)).min(1200000.0);
    if w * h * nf as f64 / (cell * cell) > max_cells {
        cell = (w * h * nf as f64 / max_cells).sqrt();
    }
    if cell > 0.42 {
        warnings.push(format!(
            "The model spans about {} m by {} m over {} floor{}, so the grid is coarse ({:.2} m). Check the scale if that looks wrong.",
            jround(w),
            jround(h),
            nf,
            if nf > 1 { "s" } else { "" },
            cell
        ));
    }
    let nx = (w / cell).ceil() as usize;
    let ny = (h / cell).ceil() as usize;
    let n = nx * ny;
    let total = n * nf;
    let mut walk = vec![0u8; total];
    let mut room_at = vec![-1i16; total];
    let mut door_at = vec![-1i16; total];
    let mut exit_at = vec![-1i16; total];
    let mut port_at = vec![0i16; total];
    let mut elev_at = vec![-1i16; total];

    let fill_poly = |f: usize, p: &[Pt], out: &mut dyn FnMut(usize)| {
        let base = f * n;
        let (mut ya, mut yb) = (f64::INFINITY, f64::NEG_INFINITY);
        for q in p {
            if q[1] < ya {
                ya = q[1]
            }
            if q[1] > yb {
                yb = q[1]
            }
        }
        let j0 = ((ya - y0) / cell).floor().max(0.0) as i64;
        let j1 = (((yb - y0) / cell).ceil() as i64).min(ny as i64 - 1);
        let mut xs: Vec<f64> = vec![];
        let mut j = j0;
        while j <= j1 {
            let y = y0 + (j as f64 + 0.5) * cell;
            xs.clear();
            let c = p.len();
            for k in 0..c {
                let a = p[k];
                let b = p[(k + 1) % c];
                if (a[1] > y) != (b[1] > y) {
                    xs.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut k = 0;
            while k + 1 < xs.len() {
                let i0 = (((xs[k] - x0) / cell - 0.5).ceil()).max(0.0) as i64;
                let i1 = ((((xs[k + 1] - x0) / cell - 0.5).floor()) as i64).min(nx as i64 - 1);
                let mut i = i0;
                while i <= i1 {
                    out(base + j as usize * nx + i as usize);
                    i += 1;
                }
                k += 2;
            }
            j += 1;
        }
    };
    let band_seg =
        |f: usize, a: Pt, b: Pt, half: f64, inset: f64, round: bool, out: &mut dyn FnMut(usize)| {
            let base = f * n;
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let mut len = hypot(dx, dy);
            if len == 0.0 {
                len = 1e-9;
            }
            let (ux, uy) = (dx / len, dy / len);
            let i0 = (((a[0].min(b[0]) - half - x0) / cell).floor()).max(0.0) as i64;
            let i1 = ((((a[0].max(b[0]) + half - x0) / cell).floor()) as i64).min(nx as i64 - 1);
            let j0 = (((a[1].min(b[1]) - half - y0) / cell).floor()).max(0.0) as i64;
            let j1 = ((((a[1].max(b[1]) + half - y0) / cell).floor()) as i64).min(ny as i64 - 1);
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    let px = x0 + (i as f64 + 0.5) * cell - a[0];
                    let py = y0 + (j as f64 + 0.5) * cell - a[1];
                    let mut t = px * ux + py * uy;
                    if round {
                        t = if t < 0.0 {
                            0.0
                        } else if t > len {
                            len
                        } else {
                            t
                        };
                        if hypot(px - t * ux, py - t * uy) <= half {
                            out(base + j as usize * nx + i as usize);
                        }
                    } else if t >= inset && t <= len - inset && (px * uy - py * ux).abs() <= half {
                        out(base + j as usize * nx + i as usize);
                    }
                    i += 1;
                }
                j += 1;
            }
        };

    let mut rooms: Vec<RoomM> = vec![];
    for (i, r) in rooms_v.iter().enumerate() {
        let p = pts(r);
        let mix: Vec<(String, f64)> = r["mix"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|e| (st(e, "p").to_string(), num(e, "pct").unwrap_or(0.0)))
                    .collect()
            })
            .unwrap_or_default();
        rooms.push(RoomM {
            name: st(r, "name").to_string(),
            floor: fi(st(r, "floor")),
            area: poly_area(&p),
            perim: poly_perimeter(&p),
            speed_mod: pos(r, "speedMod", 1.0),
            profile: st(r, "profile").to_string(),
            mix,
            load: loads::room_load(&m.rooms[i]),
            pts: p,
        });
    }
    for (ri, r) in rooms.iter().enumerate() {
        fill_poly(r.floor, &r.pts, &mut |c| {
            walk[c] = 1;
            room_at[c] = ri as i16;
        });
    }
    for r in &rooms {
        let c = r.pts.len();
        for k in 0..c {
            band_seg(
                r.floor,
                r.pts[k],
                r.pts[(k + 1) % c],
                cell * 0.75,
                0.0,
                true,
                &mut |q| walk[q] = 0,
            );
        }
    }
    for o in &obst_v {
        let f = fi(st(o, "floor"));
        let p = pts(o);
        fill_poly(f, &p, &mut |c| walk[c] = 0);
        let c = p.len();
        for k in 0..c {
            band_seg(f, p[k], p[(k + 1) % c], cell * 0.5, 0.0, true, &mut |q| {
                walk[q] = 0
            });
        }
    }
    let bl = match num(&params, "boundary") {
        Some(b) => b.max(0.0),
        None => 0.15,
    };
    let prep = |o: &Value, floor: usize| -> Opening {
        let (a, b) = (pt(o, "a"), pt(o, "b"));
        let w = hypot(b[0] - a[0], b[1] - a[1]);
        Opening {
            name: st(o, "name").to_string(),
            floor,
            a,
            b,
            width: w,
            eff: (w - 2.0 * bl).max(0.2),
            flow_override: pos(o, "flow", 0.0),
            oneway: int(o, "oneway"),
            oneway0: int(o, "oneway"),
            closed: false,
            acc_mask: vec![],
            cross: 0,
            wait: pos(o, "wait", 0.0),
            row_ends: o.get("rowEnds").and_then(|x| x.as_bool()).unwrap_or(false),
            tokens: 1.0,
            count: 0,
            first: -1.0,
            last: 0.0,
            peak: 0,
            px: 0.0,
            py: 0.0,
            room_a: -1,
            room_b: -1,
        }
    };
    let mut doors: Vec<Opening> = doors_v
        .iter()
        .map(|d| prep(d, fi(st(d, "floor"))))
        .collect();
    let mut exits: Vec<Opening> = exits_v
        .iter()
        .map(|e| prep(e, fi(st(e, "floor"))))
        .collect();
    for (di, d) in doors.iter().enumerate() {
        band_seg(d.floor, d.a, d.b, OPEN_HALF, cell * 0.4, false, &mut |c| {
            walk[c] = 1;
            door_at[c] = di as i16;
        });
    }
    for (ei, e) in exits.iter().enumerate() {
        band_seg(e.floor, e.a, e.b, OPEN_HALF, cell * 0.4, false, &mut |c| {
            walk[c] = 1;
            exit_at[c] = ei as i16;
            door_at[c] = -1;
        });
    }
    let mut links: Vec<LinkM> = vec![];
    for l in &links_v {
        let (fa, fb) = (fi(st(l, "floorA")), fi(st(l, "floorB")));
        let (a, b) = (pt(l, "a"), pt(l, "b"));
        let width = num(l, "width").unwrap_or(1.2);
        let mut run = hypot(b[0] - a[0], b[1] - a[1]);
        if run == 0.0 {
            run = 0.01;
        }
        let (ux, uy) = ((b[0] - a[0]) / run, (b[1] - a[1]) / run);
        let (px, py) = (-uy, ux);
        let rise = floor_z[fb] - floor_z[fa];
        let length = hypot(run, rise);
        let hw = width.max(0.25) / 2.0;
        let kind = st(l, "kind").to_string();
        let riser = num(l, "riser").unwrap_or(0.175);
        let tread = num(l, "tread").unwrap_or(0.25);
        let frac = if kind == "ramp" || kind == "walkway" {
            1.0
        } else {
            k_for_slope(riser / tread.max(0.01)) / K_LEVEL
        };
        let lanes = (jround(width / LANE_W) as i64).clamp(1, 8) as usize;
        let lane_scale = lanes as f64 / ((width - 2.0 * bl) / LANE_W).max(0.5);
        let eff = (width - 2.0 * bl).max(0.2);
        links.push(LinkM {
            name: st(l, "name").to_string(),
            kind,
            fa,
            fb,
            width,
            a,
            b,
            length,
            rise,
            lane_scale,
            frac,
            speed_const: pos(l, "speedConst", 0.0),
            speed_mod: pos(l, "speedMod", 1.0),
            oneway: int(l, "oneway"),
            capacity: pos(l, "capacity", 0.0),
            lanes,
            k: K_LEVEL * frac,
            area: (length * width).max(0.5),
            bottom: LinkDoor {
                eff,
                tokens: 1.0,
                count: 0,
                first: -1.0,
                last: 0.0,
            },
            top: LinkDoor {
                eff,
                tokens: 1.0,
                count: 0,
                first: -1.0,
                last: 0.0,
            },
            ux,
            uy,
            bot_seg: (
                [a[0] + px * hw, a[1] + py * hw],
                [a[0] - px * hw, a[1] - py * hw],
            ),
            top_seg: (
                [b[0] + px * hw, b[1] + py * hw],
                [b[0] - px * hw, b[1] - py * hw],
            ),
            occ: 0,
            peak: 0,
            count_up: 0,
            count_down: 0,
            room_bottom: -1,
            room_top: -1,
            in_tok: None,
            n_up: 0,
            n_down: 0,
        });
    }
    for (li, l) in links.iter().enumerate() {
        band_seg(
            l.fa,
            l.bot_seg.0,
            l.bot_seg.1,
            OPEN_HALF,
            cell * 0.4,
            false,
            &mut |c| {
                walk[c] = 1;
                port_at[c] = li as i16 + 1;
                door_at[c] = -1;
                exit_at[c] = -1;
            },
        );
        band_seg(
            l.fb,
            l.top_seg.0,
            l.top_seg.1,
            OPEN_HALF,
            cell * 0.4,
            false,
            &mut |c| {
                walk[c] = 1;
                port_at[c] = -(li as i16 + 1);
                door_at[c] = -1;
                exit_at[c] = -1;
            },
        );
    }

    let mut lifts: Vec<Lift> = vec![];
    for e in &elev_v {
        let mut served: Vec<usize> = vec![];
        for f in e["floors"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|q| q.as_str())
                    .map(|q| fi(q))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        {
            if !served.contains(&f) {
                served.push(f);
            }
        }
        served.sort();
        let disch = fi(st(e, "discharge"));
        let discharge = if served.contains(&disch) {
            disch
        } else {
            served.first().copied().unwrap_or(0)
        };
        let od = num(e, "openDelay").filter(|v| *v >= 0.0).unwrap_or(3.0);
        let cd = num(e, "closeDelay").filter(|v| *v >= 0.0).unwrap_or(3.0);
        lifts.push(Lift {
            name: st(e, "name").to_string(),
            a: pt(e, "a"),
            b: pt(e, "b"),
            queue: served.iter().map(|_| Default::default()).collect(),
            discharge,
            at: discharge,
            served,
            capacity: (int(e, "capacity")).max(1) as usize,
            speed: pos(e, "speed", 1.5),
            open_delay: od,
            close_delay: cd,
            riders: vec![],
            state: LiftState::Idle,
            timer: 0.0,
            target: -1,
            count: 0,
            trips: 0,
            peak: 0,
        });
    }
    for (ei, e) in lifts.iter().enumerate() {
        for &f in &e.served {
            band_seg(f, e.a, e.b, OPEN_HALF, cell * 0.4, false, &mut |c| {
                walk[c] = 1;
                elev_at[c] = ei as i16;
                door_at[c] = -1;
                exit_at[c] = -1;
                port_at[c] = 0;
            });
        }
    }

    // distance to the nearest wall (two-pass chamfer)
    let mut wd = vec![0f32; total];
    let dg = cell * SQRT2;
    for g in 0..total {
        wd[g] = if walk[g] != 0 { 1e9 } else { 0.0 };
    }
    for f in 0..nf {
        let base = f * n;
        for j in 0..ny {
            for i in 0..nx {
                let c = base + j * nx + i;
                if walk[c] == 0 {
                    continue;
                }
                let mut v = wd[c] as f64;
                if i > 0 {
                    v = v.min(wd[c - 1] as f64 + cell);
                } else {
                    v = cell;
                }
                if j > 0 {
                    v = v.min(wd[c - nx] as f64 + cell);
                    if i > 0 {
                        v = v.min(wd[c - nx - 1] as f64 + dg);
                    }
                    if i < nx - 1 {
                        v = v.min(wd[c - nx + 1] as f64 + dg);
                    }
                } else {
                    v = cell;
                }
                wd[c] = v as f32;
            }
        }
        for j in (0..ny).rev() {
            for i in (0..nx).rev() {
                let c = base + j * nx + i;
                if walk[c] == 0 {
                    continue;
                }
                let mut v = wd[c] as f64;
                if i < nx - 1 {
                    v = v.min(wd[c + 1] as f64 + cell);
                }
                if j < ny - 1 {
                    v = v.min(wd[c + nx] as f64 + cell);
                    if i < nx - 1 {
                        v = v.min(wd[c + nx + 1] as f64 + dg);
                    }
                    if i > 0 {
                        v = v.min(wd[c + nx - 1] as f64 + dg);
                    }
                }
                wd[c] = v as f32;
            }
        }
    }

    let ref_speed = pos(&params, "refSpeed", 1.19);
    let nb: [(i64, i64, f64); 8] = [
        (1, 0, cell),
        (-1, 0, cell),
        (0, 1, cell),
        (0, -1, cell),
        (1, 1, dg),
        (1, -1, dg),
        (-1, 1, dg),
        (-1, -1, dg),
    ];
    let mut step_cost = vec![0f32; total];
    for g in 0..total {
        if walk[g] == 0 {
            continue;
        }
        let r = room_at[g];
        let sm = if r >= 0 {
            rooms[r as usize].speed_mod
        } else {
            1.0
        };
        let wdg = wd[g] as f64;
        let pen = if wdg < 0.6 {
            1.0 + 1.1 * (0.6 - wdg) / 0.6
        } else {
            1.0
        };
        step_cost[g] = (pen / (ref_speed * sm.max(0.05))) as f32;
    }
    let mut port_cells: Vec<(Vec<usize>, Vec<usize>)> =
        links.iter().map(|_| (vec![], vec![])).collect();
    for g in 0..total {
        let p = port_at[g];
        if p > 0 {
            port_cells[p as usize - 1].0.push(g);
        } else if p < 0 {
            port_cells[(-p) as usize - 1].1.push(g);
        }
    }
    let field = |seeds: &[usize], ban: Option<&Vec<bool>>| -> Vec<f32> {
        dijkstra(
            seeds,
            ban,
            &FieldIn {
                total,
                n,
                nx,
                ny,
                walk: &walk,
                step_cost: &step_cost,
                nb: &nb,
                port_at: &port_at,
                links: &links,
                port_cells: &port_cells,
                ref_speed,
                block: None,
            },
        )
    };
    let mut elev_cells: Vec<Vec<Vec<usize>>> = lifts
        .iter()
        .map(|e| e.served.iter().map(|_| vec![]).collect())
        .collect();
    for g in 0..total {
        let ev = elev_at[g];
        if ev >= 0 {
            let f = g / n;
            if let Some(k) = lifts[ev as usize].served.iter().position(|&q| q == f) {
                elev_cells[ev as usize][k].push(g);
            }
        }
    }
    let exit_seeds: Vec<Vec<usize>> = (0..exits.len())
        .map(|ei| (0..total).filter(|&g| exit_at[g] == ei as i16).collect())
        .collect();
    let no_step: Vec<bool> = links.iter().map(|l| l.rise.abs() > 0.05).collect();
    let profiles_v = arr(mv, "profiles");
    let want_no_stairs =
        profiles_v.iter().any(|p| st(p, "stairs") == "none") && no_step.iter().any(|b| *b);
    let classes = if want_no_stairs { 2 } else { 1 };
    let mut fields = vec![];
    for cls in 0..classes {
        let ban = if cls == 1 { Some(&no_step) } else { None };
        fields.push(
            exit_seeds
                .iter()
                .map(|sd| field(sd, ban))
                .collect::<Vec<_>>(),
        );
    }
    let mut best_by_class = vec![];
    for f in &fields {
        let mut bb = vec![INF; total];
        for d in f {
            for g in 0..total {
                if d[g] < bb[g] {
                    bb[g] = d[g];
                }
            }
        }
        best_by_class.push(bb);
    }
    let mut elev_fields: Vec<Vec<ElevField>> = vec![];
    for cls in 0..classes {
        let ban = if cls == 1 { Some(&no_step) } else { None };
        let mut v = vec![];
        for (ei, e) in lifts.iter().enumerate() {
            let per: Vec<Option<Vec<f32>>> = elev_cells[ei]
                .iter()
                .map(|cells| {
                    if cells.is_empty() {
                        None
                    } else {
                        Some(field(cells, ban))
                    }
                })
                .collect();
            let mut exit_after = f64::INFINITY;
            if let Some(k) = e.served.iter().position(|&q| q == e.discharge) {
                for &g in &elev_cells[ei][k] {
                    if (best_by_class[cls][g] as f64) < exit_after {
                        exit_after = best_by_class[cls][g] as f64;
                    }
                }
            }
            v.push(ElevField { per, exit_after });
        }
        elev_fields.push(v);
    }
    let best = &best_by_class[0];
    let mut open = vec![0u8; total];
    for g in 0..total {
        let mut ok = walk[g] != 0 && best[g] != INF;
        if !ok && walk[g] != 0 {
            'e: for ef in &elev_fields[0] {
                for f in ef.per.iter().flatten() {
                    if f[g] != INF && ef.exit_after != f64::INFINITY {
                        ok = true;
                        break 'e;
                    }
                }
            }
        }
        open[g] = ok as u8;
    }
    let mut room_cells: Vec<Vec<usize>> = vec![vec![]; rooms.len()];
    for g in 0..total {
        let r = room_at[g];
        if r >= 0
            && open[g] != 0
            && exit_at[g] < 0
            && door_at[g] < 0
            && port_at[g] == 0
            && elev_at[g] < 0
        {
            room_cells[r as usize].push(g);
        }
    }
    let cell_of = |f: usize, x: f64, y: f64| -> i64 {
        let i = ((x - x0) / cell).floor();
        let j = ((y - y0) / cell).floor();
        if i < 0.0 || j < 0.0 || i >= nx as f64 || j >= ny as f64 {
            -1
        } else {
            (f * n + j as usize * nx + i as usize) as i64
        }
    };
    for d in doors.iter_mut() {
        let w = if d.width == 0.0 { 1.0 } else { d.width };
        let (ux, uy) = ((d.b[0] - d.a[0]) / w, (d.b[1] - d.a[1]) / w);
        let (px, py) = (-uy, ux);
        let (mx, my) = ((d.a[0] + d.b[0]) / 2.0, (d.a[1] + d.b[1]) / 2.0);
        let (mut ra, mut rb) = (-1i32, -1i32);
        for off in [0.35, 0.55, 0.75] {
            if ra < 0 {
                let c = cell_of(d.floor, mx + px * off, my + py * off);
                if c >= 0 && room_at[c as usize] >= 0 {
                    ra = room_at[c as usize] as i32;
                }
            }
            if rb < 0 {
                let c = cell_of(d.floor, mx - px * off, my - py * off);
                if c >= 0 && room_at[c as usize] >= 0 {
                    rb = room_at[c as usize] as i32;
                }
            }
        }
        d.px = px;
        d.py = py;
        d.room_a = ra;
        d.room_b = rb;
    }
    for e in exits.iter_mut() {
        let w = if e.width == 0.0 { 1.0 } else { e.width };
        let (ux, uy) = ((e.b[0] - e.a[0]) / w, (e.b[1] - e.a[1]) / w);
        let (px, py) = (-uy, ux);
        let (mx, my) = ((e.a[0] + e.b[0]) / 2.0, (e.a[1] + e.b[1]) / 2.0);
        let mut r = -1i32;
        for off in [0.35, 0.55, 0.75] {
            if r < 0 {
                let c = cell_of(e.floor, mx + px * off, my + py * off);
                if c >= 0 && room_at[c as usize] >= 0 {
                    r = room_at[c as usize] as i32;
                }
            }
        }
        if r < 0 {
            for off in [0.35, 0.55, 0.75] {
                if r < 0 {
                    let c = cell_of(e.floor, mx - px * off, my - py * off);
                    if c >= 0 && room_at[c as usize] >= 0 {
                        r = room_at[c as usize] as i32;
                    }
                }
            }
        }
        e.room_a = r;
    }
    for l in links.iter_mut() {
        let mb = [
            (l.bot_seg.0[0] + l.bot_seg.1[0]) / 2.0,
            (l.bot_seg.0[1] + l.bot_seg.1[1]) / 2.0,
        ];
        let mt = [
            (l.top_seg.0[0] + l.top_seg.1[0]) / 2.0,
            (l.top_seg.0[1] + l.top_seg.1[1]) / 2.0,
        ];
        for off in [0.4, 0.7, 1.0] {
            if l.room_bottom < 0 {
                let c = cell_of(l.fa, mb[0] - l.ux * off, mb[1] - l.uy * off);
                if c >= 0 && room_at[c as usize] >= 0 {
                    l.room_bottom = room_at[c as usize] as i32;
                }
            }
            if l.room_top < 0 {
                let c = cell_of(l.fb, mt[0] + l.ux * off, mt[1] + l.uy * off);
                if c >= 0 && room_at[c as usize] >= 0 {
                    l.room_top = room_at[c as usize] as i32;
                }
            }
        }
    }
    for (li, l) in links.iter().enumerate() {
        if port_cells[li].0.is_empty() || port_cells[li].1.is_empty() {
            let nm = if l.name.is_empty() {
                format!("A {}", l.kind)
            } else {
                l.name.clone()
            };
            warnings.push(format!("{nm} does not meet a room at both ends, so nobody can use it. Move its ends onto the room edges."));
        }
    }
    let regions = arr(mv, "regions")
        .iter()
        .map(|r| {
            let p = pts(r);
            RegionM {
                name: st(r, "name").to_string(),
                floor: fi(st(r, "floor")),
                area: poly_area(&p),
                pts: p,
                series: vec![],
                peak: 0.0,
            }
        })
        .collect();
    let mode_s = if !st(&params, "mode").is_empty() {
        st(&params, "mode")
    } else {
        st(mv, "mode")
    };
    let mode = mode_s == "sfpe";
    Ok(Grid {
        x0,
        y0,
        cell,
        nx,
        ny,
        n,
        total,
        floors: nf,
        w,
        h,
        floor_z,
        ref_speed,
        bl,
        walk: open,
        raw: walk,
        room_at,
        door_at,
        exit_at,
        port_at,
        elev_at,
        wd,
        lifts,
        elev_cells,
        elev_fields,
        rooms,
        doors,
        exits,
        links,
        regions,
        room_cells,
        port_cells,
        fields,
        best_by_class,
        classes,
        warnings,
        sfpe: mode,
        params,
        step_cost,
        no_step,
    })
}

// --------------------------------------------------------------------------- simulation --
#[derive(Clone, Debug)]
struct Prof {
    id: String,
    speed: f64,
    vary: f64,
    normal: bool,
    diameter: f64,
    pre_min: f64,
    pre_max: f64,
    lift: u8,
    priority: f64,
    no_stairs: bool,
    walk_escalator: bool,
    behaviour: String,
    assist: u8,
    assist_speed: f64,
    group: usize,
    lognormal: Option<(f64, f64)>,
}

pub struct Summary {
    pub total: usize,
    pub out: usize,
    pub time: f64,
    pub avg_time: f64,
    pub max_travel: f64,
    pub avg_travel: f64,
    pub max_climb: f64,
    pub avg_queue: f64,
    pub max_queue: f64,
    /// people who reached a safe place (a "stay" step or a refuge)
    pub parked: usize,
    pub parked_time: f64,
    pub assisted: usize,
    pub stuck: usize,
    pub fed_max: Option<f64>,
    pub fed03: usize,
    pub fed1: usize,
}

/// A frame of the animation: for each person (x, y, floor, place, speed) or None once out.
/// place: 0 floor, 1 stair/ramp, 2 waiting for a lift, 3 in a lift. speed: per cent of free speed, 255 = not moving off yet.
pub type Frame = Vec<Option<(f32, f32, u8, u8, u8)>>;

pub struct Sim {
    pub g: Grid,
    pub t: f64,
    pub n: usize,
    pub out: usize,
    pub done: bool,
    pub stalled: bool,
    pub warnings: Vec<String>,
    pub curve: Vec<usize>,
    pub history: Vec<(f64, Frame)>,
    pub last_out: f64,
    rnd: Rng,
    profs: Vec<Prof>,
    min_frac: f64,
    dmax: f64,
    dmax_link: f64,
    gated: bool,
    flow_max: f64,
    use_density_flow: bool,
    sfpe_line: bool,
    // per person
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    v0: Vec<f32>,
    rad: Vec<f32>,
    pub start: Vec<f32>,
    pub sp: Vec<f32>,
    pub trav: Vec<f32>,
    pub out_t: Vec<f32>,
    pub climb: Vec<f32>,
    pub st: Vec<u8>,
    pub place: Vec<u8>,
    pub fl: Vec<i8>,
    pub room0: Vec<i16>,
    pub prof: Vec<i16>,
    link_of: Vec<i16>,
    lane: Vec<i8>,
    s_pos: Vec<f32>,
    dir_up: Vec<i8>,
    pub out_exit: Vec<i16>,
    target: Vec<i16>,
    pin_t: Vec<f32>,
    pin_x: Vec<f32>,
    pin_y: Vec<f32>,
    pin_d: Vec<f32>,
    pin_f: Vec<Option<FRef>>,
    seek_x: Vec<f32>,
    seek_y: Vec<f32>,
    seek_t: Vec<f32>,
    prio: Vec<f32>,
    cls: Vec<u8>,
    pub q_t: Vec<f32>,
    use_lift: Vec<u8>,
    wait_t: Vec<f32>,
    lift_done: Vec<u8>,
    pub elev_of: Vec<i16>,
    block_by: Vec<i32>,
    block_t: Vec<f32>,
    landed: Vec<u8>,
    // state
    room_n: Vec<i32>,
    room_d: Vec<f32>,
    room_eff: Vec<f64>,
    lane_head: Vec<Vec<f32>>,
    hist: Vec<Vec<i32>>,
    room_lists: std::collections::HashMap<usize, Vec<f32>>,
    hs: f64,
    hx: usize,
    hy: usize,
    head: Vec<i32>,
    next: Vec<i32>,
    next_sample: f64,
    next_choice: f64,
    next_rec: f64,
    max_start: f64,
    pushing: bool,
    portal_cache: std::collections::HashMap<FRef, Vec<i32>>,
    nbr: Nbr,
    pub room_left: Vec<u32>,
    pub room_clear: Vec<f64>,
    gx: f64,
    gy: f64,
    // optional features
    ext: Ext,
    pub has_ext: bool,
    cf_on: bool,
    alarm_on: bool,
    bh: Vec<i16>,
    bs: Vec<i16>,
    goal_t: Vec<f32>,
    pub parked: Vec<u8>,
    arr_t: Vec<f32>,
    non_exit: Vec<u8>,
    pub role: Vec<u8>,
    carry: Vec<i32>,
    pub carried_by: Vec<i32>,
    claim: Vec<i32>,
    claimed_by: Vec<i32>,
    v0own: Vec<f32>,
    rad_own: Vec<f32>,
    cls_own: Vec<u8>,
    vmul: Vec<f32>,
    pre: Vec<f32>,
    grp: Vec<i32>,
    aware: Vec<u8>,
    pub fed: Vec<f32>,
    assisted: Vec<u8>,
    rf: Vec<Option<FRef>>,
    members: std::collections::HashMap<usize, Vec<usize>>,
    clients: Vec<usize>,
    helpers: usize,
    stuck: usize,
    pub parked_n: usize,
    last_park: f64,
    no_reach: std::collections::HashMap<usize, std::collections::HashSet<usize>>,
    dyn_fields: Vec<Vec<f32>>,
    room_fields: std::collections::HashMap<(usize, usize), usize>,
    smoke: Option<Smoke>,
    smoke_by: Vec<Vec<Vec<usize>>>,
    smoke_ix: usize,
    smoke_w: f64,
    last_smoke: f64,
    next_smoke: f64,
    next_aware: f64,
    spread_r: f64,
    assist_to: i32,
    // second set of optional features
    tg_x: Vec<f32>,
    tg_y: Vec<f32>,
    q_of: Vec<i32>,
    q_svc: Vec<i32>,
    q_join: Vec<f32>,
    q_in: Vec<u8>,
    q_near: Vec<f32>,
    pub seat_of: Vec<i32>,
    seat_by: Vec<i32>,
    tr_state: Vec<u8>,
    tr_when: Vec<f32>,
    cur_rank: Vec<i32>,
    saved: Vec<Vec<(i16, i16, f32, i32)>>,
    ex_closed: Vec<u8>,
    block: Option<Vec<u8>>,
    hold_until: f64,
    next_trig: f64,
    cur_dt: f64,
    last_serve: f64,
    point_fields: std::collections::HashMap<(usize, usize), usize>,
    /// access group of each person (0 = may use every door), of each profile, and the door cells shut to each group
    last_door: Vec<i32>,
    acc: Vec<u8>,
    acc_p: Vec<u8>,
    acc_b: Vec<Vec<u8>>,
    acc_u: Vec<Option<Vec<u8>>>,
    pub queues: Vec<QueueState>,
    pub no_seat: u32,
    /// each second: people through each door and exit so far, and people in each room
    pub hist_doors: Vec<Vec<u32>>,
    pub hist_exits: Vec<Vec<u32>>,
    pub hist_rooms: Vec<Vec<i32>>,
}

struct Nbr {
    n: usize,
    x: [f64; 256],
    y: [f64; 256],
    vx: [f64; 256],
    vy: [f64; 256],
    r: [f64; 256],
}

const BIN: f64 = 0.6;
const LINE_GIVE_T: f64 = 8.0;
const FRUIN: [[f64; 3]; 3] = [
    [1.524, 1.067, 0.478],
    [1.097, 0.914, 0.861],
    [0.640, 0.610, 2.153],
];
const D_SEP: f64 = 0.08;
const T_CR: f64 = 1.5;
const T_CRW: f64 = 2.0;
const STEER_INT: f64 = 0.1;
const BL_STEER: f64 = 0.15;
const SLOW_F: f64 = 0.1;
const FREE_PASS_T: f64 = 2.0;
const NULL_C: f64 = 0.5;
const W_SEEK: f64 = 0.5;
const W_AO: f64 = 1.0;
const W_AW: f64 = 1.0;
const W_SSEP: f64 = 2.0;
const W_SWSEP: f64 = 1.0;
const W_CNR: f64 = 0.2;
const W_PASS: f64 = 0.5;

/// Options for a run: start positions copied from elsewhere, [x, y, floor index] per person.
#[derive(Default)]
pub struct Opts {
    pub ext: Option<Ext>,
    pub positions: Option<Vec<Option<[f64; 3]>>>,
    /// a profile (index into the profiles) per occupant, e.g. people placed one by one; None keeps the room's pick
    pub profiles: Option<Vec<Option<usize>>>,
}

impl Sim {
    pub fn new(g: Grid, profiles: &[Value], loads: &[u32], opts: &Opts) -> Sim {
        let params = g.params.clone();
        let sfpe = g.sfpe;
        let seed = num(&params, "seed").map(|s| s as i32).unwrap_or(0);
        let mut rnd = Rng(if seed == 0 { 1 } else { seed } as u32);
        let mut warnings = g.warnings.clone();
        let min_frac = pos(&params, "minFrac", 0.15);
        let dmax = pos(&params, "maxDensity", 1.88);
        let dmax_link = if sfpe { dmax } else { dmax.max(3.55) };
        let gated = sfpe || params.get("limitDoorFlow").and_then(|v| v.as_bool()) == Some(true);
        let flow_max = pos(&params, "flow", 1.32);
        let use_density_flow =
            sfpe && params.get("densityFlow").and_then(|v| v.as_bool()) != Some(false);
        let profs: Vec<Prof> = profiles
            .iter()
            .map(|p| Prof {
                id: st(p, "id").to_string(),
                speed: num(p, "speed").unwrap_or(1.19),
                vary: num(p, "vary").unwrap_or(0.0),
                normal: st(p, "dist") == "normal",
                diameter: num(p, "diameter").unwrap_or(0.0),
                pre_min: num(p, "preMin").unwrap_or(0.0),
                pre_max: num(p, "preMax").unwrap_or(0.0),
                lift: match st(p, "lift") {
                    "always" => 1,
                    "quicker" => 2,
                    _ => 0,
                },
                priority: num(p, "priority").unwrap_or(0.0),
                no_stairs: st(p, "stairs") == "none",
                walk_escalator: st(p, "escalator") == "walk",
                behaviour: st(p, "behaviour").to_string(),
                assist: match st(p, "assist") {
                    "needs" => 1,
                    "gives" => 2,
                    _ => 0,
                },
                assist_speed: num(p, "assistSpeed").unwrap_or(0.0),
                group: num(p, "group")
                    .map(|v| if v > 0.0 { v as usize } else { 0 })
                    .unwrap_or(0),
                lognormal: if st(p, "preDist") == "lognormal"
                    && num(p, "preMean").unwrap_or(0.0) > 0.0
                {
                    Some((
                        num(p, "preMean").unwrap(),
                        num(p, "preSd").unwrap_or(0.0).max(0.0),
                    ))
                } else {
                    None
                },
            })
            .collect();
        let classes = g.classes;
        let cls_of = |p: &Prof| -> u8 { (p.no_stairs && classes > 1) as u8 };
        // rooms filled from a mix of profiles
        let mix_for = |r: &RoomM| -> Vec<(usize, f64)> {
            let mut out = vec![];
            let mut tot = 0.0;
            for (pid, pct) in &r.mix {
                let ix = profs.iter().position(|q| &q.id == pid);
                let w = pct.max(0.0);
                if let Some(ix) = ix {
                    if w > 0.0 {
                        out.push((ix, w));
                        tot += w;
                    }
                }
            }
            if out.is_empty() {
                let ix = profs.iter().position(|q| q.id == r.profile).unwrap_or(0);
                return vec![(ix, 1.0)];
            }
            out.into_iter().map(|(i, w)| (i, w / tot)).collect()
        };
        let mut nn = 0usize;
        let per_room: Vec<u32> = g
            .rooms
            .iter()
            .enumerate()
            .map(|(ri, r)| {
                let l = loads[ri];
                if l > 0 && g.room_cells[ri].is_empty() {
                    warnings.push(format!("{} has no route to an exit, so its {} occupants are left out. Add a door, stair or lift.", r.name, l));
                    return 0;
                }
                nn += l as usize;
                l
            })
            .collect();
        let n = nn;
        let mut s = Sim {
            t: 0.0,
            n,
            out: 0,
            done: n == 0,
            stalled: false,
            warnings: vec![],
            curve: vec![0],
            history: vec![],
            last_out: 0.0,
            rnd: Rng(0),
            profs: profs.clone(),
            min_frac,
            dmax,
            dmax_link,
            gated,
            flow_max,
            use_density_flow,
            sfpe_line: sfpe
                && params
                    .get("sfpeLine")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            x: vec![0.0; n],
            y: vec![0.0; n],
            vx: vec![0.0; n],
            vy: vec![0.0; n],
            v0: vec![0.0; n],
            rad: vec![0.0; n],
            start: vec![0.0; n],
            sp: vec![0.0; n],
            trav: vec![0.0; n],
            out_t: vec![0.0; n],
            climb: vec![0.0; n],
            st: vec![0; n],
            place: vec![0; n],
            fl: vec![0; n],
            room0: vec![0; n],
            prof: vec![0; n],
            link_of: vec![-1; n],
            lane: vec![0; n],
            s_pos: vec![0.0; n],
            dir_up: vec![0; n],
            out_exit: vec![-1; n],
            target: vec![0; n],
            pin_t: vec![0.0; n],
            pin_x: vec![0.0; n],
            pin_y: vec![0.0; n],
            pin_d: vec![0.0; n],
            pin_f: vec![None; n],
            seek_x: vec![0.0; n],
            seek_y: vec![0.0; n],
            seek_t: vec![-9.0; n],
            prio: vec![0.0; n],
            cls: vec![0; n],
            q_t: vec![0.0; n],
            use_lift: vec![0; n],
            wait_t: vec![0.0; n],
            lift_done: vec![0; n],
            elev_of: vec![-1; n],
            block_by: vec![-1; n],
            block_t: vec![0.0; n],
            landed: vec![0; n],
            room_n: vec![0; g.rooms.len()],
            room_d: vec![0.0; g.rooms.len()],
            room_eff: g
                .rooms
                .iter()
                .map(|r| (r.area - r.perim * g.bl).max(1.0))
                .collect(),
            lane_head: g.links.iter().map(|l| vec![0f32; l.lanes * 2]).collect(),
            hist: vec![],
            room_lists: Default::default(),
            hs: SENSE,
            hx: (g.w / SENSE).ceil() as usize + 1,
            hy: (g.h / SENSE).ceil() as usize + 1,
            head: vec![],
            next: vec![0; n],
            next_sample: 1.0,
            next_choice: 1.0,
            next_rec: 0.0,
            max_start: 0.0,
            pushing: false,
            portal_cache: Default::default(),
            nbr: Nbr {
                n: 0,
                x: [0.0; 256],
                y: [0.0; 256],
                vx: [0.0; 256],
                vy: [0.0; 256],
                r: [0.0; 256],
            },
            room_left: per_room.clone(),
            room_clear: per_room
                .iter()
                .map(|l| if *l > 0 { -1.0 } else { 0.0 })
                .collect(),
            gx: 0.0,
            gy: 0.0,
            ext: Ext::default(),
            has_ext: false,
            cf_on: false,
            alarm_on: false,
            bh: vec![-1; n],
            bs: vec![0; n],
            goal_t: vec![-1.0; n],
            parked: vec![0; n],
            arr_t: vec![0.0; n],
            non_exit: vec![0; n],
            role: vec![0; n],
            carry: vec![-1; n],
            carried_by: vec![-1; n],
            claim: vec![-1; n],
            claimed_by: vec![-1; n],
            v0own: vec![0.0; n],
            rad_own: vec![0.0; n],
            cls_own: vec![0; n],
            vmul: vec![1.0; n],
            pre: vec![0.0; n],
            grp: vec![-1; n],
            aware: vec![1; n],
            fed: vec![0.0; n],
            assisted: vec![0; n],
            rf: vec![None; n],
            members: Default::default(),
            clients: vec![],
            helpers: 0,
            stuck: 0,
            parked_n: 0,
            last_park: 0.0,
            no_reach: Default::default(),
            tg_x: vec![0.0; n],
            tg_y: vec![0.0; n],
            q_of: vec![-1; n],
            q_svc: vec![-1; n],
            q_join: vec![0.0; n],
            q_in: vec![0; n],
            q_near: vec![0.0; n],
            seat_of: vec![-1; n],
            seat_by: vec![],
            tr_state: vec![],
            tr_when: vec![],
            cur_rank: vec![NO_RANK; n],
            saved: vec![vec![]; n],
            ex_closed: vec![],
            block: None,
            hold_until: 0.0,
            next_trig: 0.0,
            cur_dt: 0.05,
            last_serve: 0.0,
            point_fields: Default::default(),
            last_door: vec![-1; n],
            acc: vec![],
            acc_p: vec![],
            acc_b: vec![],
            acc_u: vec![],
            queues: vec![],
            no_seat: 0,
            hist_doors: vec![],
            hist_exits: vec![],
            hist_rooms: vec![],
            dyn_fields: vec![],
            room_fields: Default::default(),
            smoke: None,
            smoke_by: vec![],
            smoke_ix: 0,
            smoke_w: 0.0,
            last_smoke: 0.0,
            next_smoke: 0.0,
            next_aware: 1.0,
            spread_r: 0.0,
            assist_to: -1,
            g,
        };
        s.head = vec![-1; s.hx * s.hy * s.g.floors];
        // placement
        let mut occ = vec![0u16; s.g.total];
        let mut a = 0usize;
        for (ri, &l) in per_room.iter().enumerate() {
            let cells = s.g.room_cells[ri].clone();
            let mix = mix_for(&s.g.rooms[ri]);
            let picks = allocate(&mut rnd, l as usize, &mix);
            let mut stranded = 0;
            for k in 0..l as usize {
                let pix = picks.get(k).copied().unwrap_or(0);
                let p = profs.get(pix).cloned().unwrap_or_else(|| profs[0].clone());
                let mut best_cell = cells[0];
                let mut bs = 1e9f64;
                for _ in 0..10 {
                    let c = cells[(rnd.next() * cells.len() as f64) as usize];
                    let get = |q: i64| -> f64 {
                        if q >= 0 && (q as usize) < occ.len() {
                            occ[q as usize] as f64
                        } else {
                            0.0
                        }
                    };
                    let ci = c as i64;
                    let nx = s.g.nx as i64;
                    let sc = occ[c] as f64 * 4.0
                        + get(ci - 1)
                        + get(ci + 1)
                        + get(ci - nx)
                        + get(ci + nx)
                        + if (s.g.wd[c] as f64) < 0.3 { 2.0 } else { 0.0 };
                    if sc < bs {
                        bs = sc;
                        best_cell = c;
                        if sc == 0.0 {
                            break;
                        }
                    }
                }
                occ[best_cell] = occ[best_cell].wrapping_add(1);
                let f = best_cell / s.g.n;
                let c0 = best_cell - f * s.g.n;
                let i = c0 % s.g.nx;
                let j = (c0 - i) / s.g.nx;
                s.x[a] = (s.g.x0 + (i as f64 + 0.2 + 0.6 * rnd.next()) * s.g.cell) as f32;
                s.y[a] = (s.g.y0 + (j as f64 + 0.2 + 0.6 * rnd.next()) * s.g.cell) as f32;
                s.fl[a] = f as i8;
                s.room0[a] = ri as i16;
                s.prof[a] = pix as i16;
                s.v0[a] = sample_speed(&mut rnd, &p) as f32;
                s.rad[a] = ((if p.diameter > 0.0 {
                    p.diameter
                } else {
                    2.0 * BODY
                }) / 2.0)
                    .max(0.1) as f32;
                let pm = p.pre_min.max(0.0);
                let px2 = pm.max(p.pre_max);
                s.start[a] = (pm + (px2 - pm) * rnd.next()) as f32;
                s.use_lift[a] = p.lift;
                s.prio[a] = (if p.priority > 0.0 { p.priority } else { 1.0 }).max(0.1) as f32;
                s.cls[a] = cls_of(&p);
                if s.cls[a] != 0 && !s.step_free_ok(cells[0]) {
                    stranded += 1;
                }
                let _ = p.lift;
                a += 1;
            }
            if stranded > 0 {
                warnings.push(format!(
                    "{} occupant{} in {} cannot use stairs and have no step-free route out. Add a lift that serves this floor, or change the profile.",
                    stranded,
                    if stranded > 1 { "s" } else { "" },
                    s.g.rooms[ri].name
                ));
            }
        }
        if let Some(ps) = &opts.positions {
            for (k, q) in ps.iter().enumerate() {
                let Some(q) = q else { continue };
                if k >= n {
                    break;
                }
                let f = q[2] as usize;
                let i = ((q[0] - s.g.x0) / s.g.cell).floor();
                let j = ((q[1] - s.g.y0) / s.g.cell).floor();
                if i < 0.0 || j < 0.0 || i >= s.g.nx as f64 || j >= s.g.ny as f64 || f >= s.g.floors
                {
                    continue;
                }
                let c = f * s.g.n + j as usize * s.g.nx + i as usize;
                if s.g.walk[c] == 0 {
                    continue;
                }
                s.x[k] = q[0] as f32;
                s.y[k] = q[1] as f32;
                s.fl[k] = f as i8;
                if s.g.room_at[c] >= 0 {
                    s.room0[k] = s.g.room_at[c];
                }
            }
        }
        if let Some(pr) = &opts.profiles {
            for (k, q) in pr.iter().enumerate() {
                let Some(pix) = *q else { continue };
                if k >= n || pix >= profs.len() {
                    continue;
                }
                let p = profs[pix].clone();
                s.prof[k] = pix as i16;
                s.v0[k] = sample_speed(&mut rnd, &p) as f32;
                s.rad[k] = ((if p.diameter > 0.0 {
                    p.diameter
                } else {
                    2.0 * BODY
                }) / 2.0)
                    .max(0.1) as f32;
                let pm = p.pre_min.max(0.0);
                let px2 = pm.max(p.pre_max);
                s.start[k] = (pm + (px2 - pm) * rnd.next()) as f32;
                s.use_lift[k] = p.lift;
                s.prio[k] = (if p.priority > 0.0 { p.priority } else { 1.0 }).max(0.1) as f32;
                s.cls[k] = cls_of(&p);
            }
        }
        // ---- optional features (engine.js opts.ext): all off unless the project uses them ----
        let mut ext = opts.ext.clone().unwrap_or_default();
        let ne = s.g.exits.len();
        for b in ext.behaviours.iter_mut() {
            for sx in b.steps.iter_mut() {
                if sx.t == StepKind::Exits {
                    sx.mask = vec![0u8; ne];
                    for &e in &sx.exits {
                        if e < ne {
                            sx.mask[e] = 1;
                        }
                    }
                }
            }
        }
        let beh_ix = |id: &str| ext.behaviours.iter().position(|b| b.id == id);
        for i in 0..n {
            let p = profs
                .get(s.prof[i] as usize)
                .cloned()
                .unwrap_or_else(|| profs[0].clone());
            if let Some((m, sd)) = p.lognormal {
                // lognormal pre-movement from the profile's mean and standard deviation (s)
                let s2 = (1.0 + (sd * sd) / (m * m)).ln();
                let mu = m.ln() - s2 / 2.0;
                let u1 = rnd.next().max(1e-9);
                let u2 = rnd.next();
                let z = (-2.0 * u1.ln()).sqrt() * (6.283185307 * u2).cos();
                s.start[i] = (mu + s2.sqrt() * z).exp() as f32;
            }
            s.pre[i] = s.start[i];
            if !p.behaviour.is_empty() {
                if let Some(k) = beh_ix(&p.behaviour) {
                    s.bh[i] = k as i16;
                }
            }
            if p.assist == 1 {
                s.role[i] = 1;
                s.clients.push(i);
            } else if p.assist == 2 {
                s.role[i] = 2;
                s.helpers += 1;
            }
        }
        // groups: same profile, same room, groups of the profile's size; start together at the slowest pace
        if opts.positions.is_none() && profs.iter().any(|p| p.group > 1) {
            let mut k0 = 0usize;
            for (ri, &l) in per_room.iter().enumerate() {
                let mut by_p: Vec<(usize, Vec<usize>)> = vec![];
                for i in k0..k0 + l as usize {
                    if s.role[i] != 0 {
                        continue;
                    }
                    let pix = s.prof[i] as usize;
                    if profs.get(pix).map(|p| p.group).unwrap_or(0) > 1 {
                        match by_p.iter_mut().find(|e| e.0 == pix) {
                            Some(e) => e.1.push(i),
                            None => by_p.push((pix, vec![i])),
                        }
                    }
                }
                for (pix, list) in by_p {
                    let gsz = profs[pix].group;
                    let mut q = 0;
                    while q < list.len() {
                        let g0: Vec<usize> = list[q..(q + gsz).min(list.len())].to_vec();
                        q += gsz;
                        if g0.len() < 2 {
                            continue;
                        }
                        let lead = g0[0];
                        let (mut st0, mut vmin) = (0f32, f32::INFINITY);
                        for &i in &g0 {
                            if s.start[i] > st0 {
                                st0 = s.start[i];
                            }
                            if s.v0[i] < vmin {
                                vmin = s.v0[i];
                            }
                        }
                        s.members.insert(lead, g0[1..].to_vec());
                        for (k, &i) in g0.iter().enumerate() {
                            s.grp[i] = lead as i32;
                            s.start[i] = st0;
                            s.pre[i] = st0;
                            s.v0[i] = vmin;
                            if k > 0 {
                                let an = rnd.next() * 6.283;
                                let d = 0.5 + 0.4 * rnd.next();
                                let nx2 = s.x[lead] as f64 + an.cos() * d;
                                let ny2 = s.y[lead] as f64 + an.sin() * d;
                                let c = s.cell_of(s.fl[lead] as usize, nx2, ny2);
                                if c >= 0
                                    && s.g.walk[c as usize] != 0
                                    && s.g.room_at[c as usize] == ri as i16
                                {
                                    s.x[i] = nx2 as f32;
                                    s.y[i] = ny2 as f32;
                                    s.fl[i] = s.fl[lead];
                                }
                            }
                        }
                    }
                }
                k0 += l as usize;
            }
        }
        // alarm by floor; awareness spread
        s.spread_r = if ext.spread > 0.0 { ext.spread } else { 0.0 };
        if let Some(al) = &ext.alarm {
            for i in 0..n {
                let a0 = al.get(s.fl[i] as usize).copied().unwrap_or(0.0);
                if a0 > 0.0 {
                    s.start[i] = (a0 + s.pre[i] as f64) as f32;
                    if s.spread_r > 0.0 {
                        s.aware[i] = 0;
                    }
                }
            }
        }
        let mut n_arrive = 0;
        for ar in &ext.arrivals {
            let rate = if ar.rate > 0.0 { ar.rate } else { 1.0 };
            for j in 0..ar.count {
                let i = ar.first + j;
                if i >= n {
                    continue;
                }
                s.place[i] = 5;
                s.start[i] = (ar.from + j as f64 / rate) as f32;
                s.pre[i] = 0.0;
                s.aware[i] = 1;
                n_arrive += 1;
            }
        }
        for &c in &s.clients.clone() {
            s.start[c] = f32::INFINITY;
        }
        if !s.clients.is_empty() && s.helpers == 0 {
            s.stuck = s.clients.len();
            warnings.push(format!("{} people need help to move but no profile gives help, so they stay where they are. Give a profile \"Gives help\".", s.clients.len()));
        }
        s.assist_to = ext.assist_to;
        s.cf_on = ext.counterflow;
        if let Some(sm) = &ext.smoke {
            if !sm.dev.is_empty() && sm.times.len() > 1 {
                let nf = s.g.floors;
                s.smoke_by = vec![vec![vec![]; nf]; 4];
                for (k, d) in sm.dev.iter().enumerate() {
                    if (d.q as usize) < 4 && d.floor < nf {
                        s.smoke_by[d.q as usize][d.floor].push(k);
                    }
                }
                s.smoke = Some(sm.clone());
            }
        }
        s.alarm_on = ext.alarm.is_some();
        let mut ext = ext;
        // exits a behaviour step may use
        s.queues = ext
            .queues
            .iter()
            .map(|q| QueueState {
                svc: vec![(-1, -1.0); q.services.len()],
                ..Default::default()
            })
            .collect();
        for q in ext.queues.iter_mut() {
            if !(q.spacing > 0.0) {
                q.spacing = 0.6;
            }
        }
        s.seat_by = vec![-1; ext.targets.len()];
        s.ex_closed = vec![0; s.g.exits.len()];
        if !ext.triggers.is_empty() {
            s.tr_state = vec![0; n * ext.triggers.len()];
            s.tr_when = vec![0.0; n * ext.triggers.len()];
        }
        for d in ext.door_states.iter_mut() {
            d.sched
                .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            d.k = 0;
            for q in &d.sched {
                if q.0 > s.hold_until {
                    s.hold_until = q.0;
                }
            }
        }
        for b in &ext.behaviours {
            for sx in &b.steps {
                if sx.t == StepKind::Until && sx.s > s.hold_until {
                    s.hold_until = sx.s;
                }
            }
        }
        let (n_rooms, n_profs) = (s.g.rooms.len(), profs.len());
        for k in 0..ext.triggers.len() {
            let (f, x, y) = (ext.triggers[k].floor, ext.triggers[k].x, ext.triggers[k].y);
            let c = s.cell_of(f, x, y);
            let tr = &mut ext.triggers[k];
            tr.room = if c >= 0 {
                s.g.room_at[c as usize] as i32
            } else {
                -1
            };
            tr.used = 0;
            if !(tr.r > 0.0) {
                tr.r = 5.0;
            }
            if let Some(rs) = &tr.rooms {
                tr.room_mask = vec![0; n_rooms];
                for &r in rs {
                    if r < n_rooms {
                        tr.room_mask[r] = 1;
                    }
                }
            }
            if let Some(ps) = &tr.profiles {
                tr.prof_mask = vec![0; n_profs];
                for &r in ps {
                    if r < n_profs {
                        tr.prof_mask[r] = 1;
                    }
                }
            }
            if tr.from > s.hold_until {
                s.hold_until = tr.from;
            }
        }
        ext.door_accept.retain(|d| d.0 < s.g.doors.len());
        let mut shut_note = None;
        if !ext.door_accept.is_empty() {
            let mut keys: Vec<String> = vec![String::new()];
            s.acc_p = (0..n_profs)
                .map(|pi| {
                    let k = ext
                        .door_accept
                        .iter()
                        .filter(|d| !d.1.contains(&pi))
                        .map(|d| d.0.to_string())
                        .collect::<Vec<_>>()
                        .join(",");
                    match keys.iter().position(|q| *q == k) {
                        Some(g2) => g2 as u8,
                        None => {
                            keys.push(k);
                            (keys.len() - 1) as u8
                        }
                    }
                })
                .collect();
            s.acc_b = vec![vec![]];
            for key in keys.iter().skip(1) {
                let set: Vec<i16> = key.split(',').filter_map(|v| v.parse().ok()).collect();
                s.acc_b.push(
                    (0..s.g.total)
                        .map(|q| (s.g.door_at[q] >= 0 && set.contains(&s.g.door_at[q])) as u8)
                        .collect(),
                );
            }
            for d in &ext.door_accept {
                let mut m2 = vec![0u8; n_profs];
                for &pi in &d.1 {
                    if pi < n_profs {
                        m2[pi] = 1;
                    }
                }
                s.g.doors[d.0].acc_mask = m2;
            }
            s.acc = (0..n)
                .map(|i| s.acc_p.get(s.prof[i] as usize).copied().unwrap_or(0))
                .collect();
            s.acc_u = vec![None; s.acc_b.len()];
            s.build_acc_fields();
            s.build_lift_fields();
            let mut shut = 0;
            for i in 0..n {
                if s.acc[i] == 0 {
                    continue;
                }
                let g2 = s.cell_of(s.fl[i] as usize, s.x[i] as f64, s.y[i] as f64);
                if g2 >= 0 && !s.g.fields[s.fc(i)].iter().any(|d| d[g2 as usize] != INF) {
                    shut += 1;
                }
            }
            if shut > 0 {
                shut_note = Some(format!(
                    "{shut} {} no way out through the doors their profile may use.",
                    if shut > 1 {
                        "people have"
                    } else {
                        "person has"
                    }
                ));
            }
        }
        if let Some(w) = shut_note {
            warnings.push(w);
        }
        s.has_ext = !ext.door_accept.is_empty()
            || !ext.behaviours.is_empty()
            || !s.clients.is_empty()
            || s.helpers > 0
            || !s.members.is_empty()
            || ext.alarm.is_some()
            || n_arrive > 0
            || s.smoke.is_some()
            || s.cf_on
            || !ext.triggers.is_empty()
            || !ext.queues.is_empty()
            || !ext.targets.is_empty()
            || !ext.door_states.is_empty();
        s.ext = ext;
        s.warnings = warnings;
        s.rnd = rnd;
        // route choice histograms
        s.hist = (0..s.g.exits.len())
            .map(|e| {
                let d = &s.g.fields[0][e];
                let mut mx = 0f32;
                for v in d {
                    if *v != INF && *v > mx {
                        mx = *v;
                    }
                }
                vec![0i32; (mx as f64 / BIN).ceil() as usize + 2]
            })
            .collect();
        for i in 0..n {
            if s.start[i] as f64 > s.max_start && s.start[i] != f32::INFINITY {
                s.max_start = s.start[i] as f64;
            }
        }
        s.reassign(true);
        s
    }

    fn cell_of(&self, f: usize, px: f64, py: f64) -> i64 {
        let g = &self.g;
        let i = ((px - g.x0) / g.cell).floor();
        let j = ((py - g.y0) / g.cell).floor();
        if i < 0.0 || j < 0.0 || i >= g.nx as f64 || j >= g.ny as f64 {
            -1
        } else {
            (f * g.n + j as usize * g.nx + i as usize) as i64
        }
    }
    fn fld(&self, r: FRef) -> &Vec<f32> {
        match r {
            FRef::Exit(c, e) => &self.g.fields[c][e],
            FRef::Elev(c, k, si) => self.g.elev_fields[c][k].per[si]
                .as_ref()
                .expect("lift field"),
            FRef::Dyn(k) => &self.dyn_fields[k],
        }
    }
    /// A route field read between cell centres (bilinear over the walkable cells that have a route).
    fn field_at(&self, r: FRef, f: usize, px: f64, py: f64, g: usize) -> f64 {
        let gr = &self.g;
        let d = self.fld(r);
        let gx2 = (px - gr.x0) / gr.cell - 0.5;
        let gy2 = (py - gr.y0) / gr.cell - 0.5;
        let (i0, j0) = (gx2.floor(), gy2.floor());
        let (fx2, fy2) = (gx2 - i0, gy2 - j0);
        let base = f * gr.n;
        let (mut sum, mut wsum) = (0.0, 0.0);
        for dj in 0..2 {
            for di in 0..2 {
                let (ii, jj) = (i0 as i64 + di, j0 as i64 + dj);
                if ii < 0 || jj < 0 || ii >= gr.nx as i64 || jj >= gr.ny as i64 {
                    continue;
                }
                let k = base + jj as usize * gr.nx + ii as usize;
                if gr.walk[k] == 0 || d[k] == INF {
                    continue;
                }
                let w = (if di == 1 { fx2 } else { 1.0 - fx2 })
                    * (if dj == 1 { fy2 } else { 1.0 - fy2 });
                sum += w * d[k] as f64;
                wsum += w;
            }
        }
        if wsum > 1e-6 {
            sum / wsum
        } else {
            d[g] as f64
        }
    }
    fn step_free_ok(&self, g: usize) -> bool {
        if self.g.best_by_class.len() < 2 {
            return true;
        }
        if self.g.best_by_class[1][g] != INF {
            return true;
        }
        let f = g / self.g.n;
        for (k, el) in self.g.lifts.iter().enumerate() {
            let fld = &self.g.elev_fields[1][k];
            if fld.exit_after == f64::INFINITY {
                continue;
            }
            let Some(si) = el.served.iter().position(|&q| q == f) else {
                continue;
            };
            if let Some(per) = &fld.per[si] {
                if per[g] != INF {
                    return true;
                }
            }
        }
        false
    }
    /// The field this person follows at cell g: their lift's, when they are heading for one on this floor.
    fn route_field(&self, i: usize, g: usize) -> FRef {
        let base = FRef::Exit(self.fc(i), self.target[i] as usize);
        let k = self.elev_of[i];
        if k >= 0 {
            let k = k as usize;
            if let Some(si) = self.g.lifts[k]
                .served
                .iter()
                .position(|&q| q == self.fl[i] as usize)
            {
                if let Some(per) = &self.g.elev_fields[self.fc(i)][k].per[si] {
                    if per[g] != INF {
                        return FRef::Elev(self.fc(i), k, si);
                    }
                }
            }
        }
        base
    }
    fn lift_ride(&self, k: usize, lvl: usize) -> f64 {
        let el = &self.g.lifts[k];
        (self.g.floor_z[lvl] - self.g.floor_z[el.discharge]).abs() / el.speed
            + el.open_delay
            + el.close_delay
    }
    fn room_density(&self, ri: i32) -> f64 {
        if ri >= 0 {
            self.room_d[ri as usize] as f64
        } else {
            0.0
        }
    }
    fn exit_rate(&self, e: usize) -> f64 {
        let ex = &self.g.exits[e];
        let d = self.room_density(ex.room_a).max(1.9);
        let fr = if ex.flow_override > 0.0 {
            ex.flow_override
        } else if self.use_density_flow {
            specific_flow(d, K_LEVEL)
        } else {
            self.flow_max
        };
        fr * ex.eff
    }
    fn count_closer(&self, r: i32, e: usize, d: f32) -> usize {
        if r < 0 {
            return 0;
        }
        let Some(l) = self.room_lists.get(&(r as usize * self.g.exits.len() + e)) else {
            return 0;
        };
        l.partition_point(|v| *v < d)
    }
    fn list_insert(&mut self, r: i32, e: usize, d: f32) {
        if r < 0 {
            return;
        }
        let key = r as usize * self.g.exits.len() + e;
        let l = self.room_lists.entry(key).or_default();
        let lo = l.partition_point(|v| *v < d);
        l.insert(lo, d);
    }
    fn list_remove(&mut self, r: i32, e: usize, d: f32) {
        if r < 0 {
            return;
        }
        let key = r as usize * self.g.exits.len() + e;
        if let Some(l) = self.room_lists.get_mut(&key) {
            let lo = l.partition_point(|v| *v < d);
            if lo < l.len() && l[lo] == d {
                l.remove(lo);
            }
        }
    }
    fn reassign(&mut self, first: bool) {
        let ne = self.g.exits.len();
        for h in self.hist.iter_mut() {
            h.iter_mut().for_each(|v| *v = 0);
        }
        let n = self.n;
        if !first {
            for i in 0..n {
                if self.st[i] == 2 || self.place[i] != 0 {
                    continue;
                }
                let g = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
                if g < 0 {
                    continue;
                }
                let t = self.target[i] as usize;
                let d = self.g.fields[self.fc(i)][t][g as usize];
                if d != INF {
                    let len = self.hist[t].len();
                    let b = (len - 1).min((d as f64 / BIN) as usize);
                    self.hist[t][b] += 1;
                }
            }
        }
        self.room_lists.clear();
        if !first {
            for j in 0..n {
                if self.st[j] == 2 || self.place[j] != 0 {
                    continue;
                }
                let gj = self.cell_of(self.fl[j] as usize, self.x[j] as f64, self.y[j] as f64);
                if gj < 0 || self.g.room_at[gj as usize] < 0 {
                    continue;
                }
                let t = self.target[j] as usize;
                let dj = self.g.fields[self.fc(j)][t][gj as usize];
                if dj == INF {
                    continue;
                }
                let key = self.g.room_at[gj as usize] as usize * ne + t;
                self.room_lists.entry(key).or_default().push(dj);
            }
        }
        for l in self.room_lists.values_mut() {
            l.sort_by(|a, b| a.partial_cmp(b).unwrap());
        }
        for i in 0..n {
            if self.st[i] == 2 || self.place[i] != 0 {
                continue;
            }
            let g = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
            if g < 0 {
                continue;
            }
            let g = g as usize;
            if self.has_ext && self.grp[i] >= 0 && self.grp[i] != i as i32 {
                let l = self.grp[i] as usize;
                self.target[i] = self.target[l];
                self.elev_of[i] = self.elev_of[l];
                continue;
            }
            if self.has_ext && self.non_exit[i] != 0 {
                continue;
            }
            let cur: i32 = if first || (self.has_ext && !self.exit_ok(i, self.target[i] as usize)) {
                -1
            } else {
                self.target[i] as i32
            };
            let scale = self.g.ref_speed / self.v0[i] as f64;
            let (mut best_e, mut best_t, mut cur_t) = (cur, f64::INFINITY, f64::INFINITY);
            let fci = self.fc(i);
            for e in 0..ne {
                let d = self.g.fields[fci][e][g];
                if d == INF {
                    continue;
                }
                if self.has_ext && !self.exit_ok(i, e) {
                    continue;
                }
                let walk_t = d as f64 * scale;
                let my_r = self.g.room_at[g] as i32;
                let ex_r = self.g.exits[e].room_a;
                let mut ahead = self.count_closer(my_r, e, d);
                if ex_r != my_r {
                    ahead += self.count_closer(ex_r, e, d);
                }
                let tt = walk_t.max(ahead as f64 / self.exit_rate(e).max(0.05)) + 0.1 * walk_t;
                if e as i32 == cur {
                    cur_t = tt;
                }
                if tt < best_t {
                    best_t = tt;
                    best_e = e as i32;
                }
            }
            if best_e < 0 {
                continue;
            }
            if best_e != cur && (cur < 0 || best_t < 0.85 * cur_t) {
                let r_i = self.g.room_at[g] as i32;
                if cur >= 0 {
                    let d = self.g.fields[fci][cur as usize][g];
                    self.list_remove(r_i, cur as usize, d);
                }
                let d = self.g.fields[fci][best_e as usize][g];
                self.list_insert(r_i, best_e as usize, d);
                self.target[i] = best_e as i16;
            }
            if self.use_lift[i] != 0
                && self.lift_done[i] == 0
                && !self.g.lifts.is_empty()
                && self.place[i] == 0
            {
                let (mut b_e, mut b_t) = (-1i32, f64::INFINITY);
                let fli = self.fl[i] as usize;
                for k in 0..self.g.lifts.len() {
                    let ev = &self.g.lifts[k];
                    let fld = &self.g.elev_fields[fci][k];
                    let Some(si) = ev.served.iter().position(|&q| q == fli) else {
                        continue;
                    };
                    if fli == ev.discharge
                        || fld.per[si].is_none()
                        || fld.exit_after == f64::INFINITY
                    {
                        continue;
                    }
                    let d = fld.per[si].as_ref().unwrap()[g];
                    if d == INF {
                        continue;
                    }
                    let q = (ev.queue[si].len() + ev.riders.len()) as f64;
                    let cap = ev.capacity as f64;
                    let tt = d as f64 * scale
                        + self.lift_ride(k, fli) * (1.0 + (q / cap).floor())
                        + q / cap * 8.0
                        + fld.exit_after * scale;
                    if tt < b_t {
                        b_t = tt;
                        b_e = k as i32;
                    }
                }
                self.elev_of[i] = if b_e >= 0 && (self.use_lift[i] == 1 || b_t < best_t) {
                    b_e as i16
                } else {
                    -1
                };
            }
        }
    }

    /// Direction downhill on cost field (cls, exit) at cell g; sets self.gx, self.gy.
    fn dir_at(&mut self, r: FRef, g: usize) -> bool {
        let gr = &self.g;
        let d = self.fld(r);
        let walk = &gr.walk;
        let (n, nx, ny) = (gr.n, gr.nx, gr.ny);
        let f = g / n;
        let c = g - f * n;
        let i = c % nx;
        let j = (c - i) / nx;
        if i > 0 && i < nx - 1 && j > 0 && j < ny - 1 {
            let (l, r, u, dd) = (d[g - 1], d[g + 1], d[g - nx], d[g + nx]);
            if l != INF
                && r != INF
                && u != INF
                && dd != INF
                && walk[g - 1] != 0
                && walk[g + 1] != 0
                && walk[g - nx] != 0
                && walk[g + nx] != 0
            {
                let mut gx = l as f64 - r as f64;
                let mut gy = u as f64 - dd as f64;
                let len = hypot(gx, gy);
                if len > 1e-4 {
                    gx /= len;
                    gy /= len;
                    let si = i as i64 + jround(gx) as i64;
                    let sj = j as i64 + jround(gy) as i64;
                    let k = (f * n) as i64 + sj * nx as i64 + si;
                    let k = k as usize;
                    if walk[k] == 0 || d[k] <= d[g] {
                        self.gx = gx;
                        self.gy = gy;
                        return true;
                    }
                }
            }
        }
        let mut best_g = 0.0;
        let (mut gx, mut gy) = (0.0, 0.0);
        let here = d[g];
        if here == INF {
            self.gx = 0.0;
            self.gy = 0.0;
            return false;
        }
        let cell = gr.cell;
        let q: [(i64, i64, f64, f64); 8] = [
            (1, 0, cell, 1.0),
            (-1, 0, cell, 1.0),
            (0, 1, cell, 1.0),
            (0, -1, cell, 1.0),
            (1, 1, cell * SQRT2, SQRT2),
            (1, -1, cell * SQRT2, SQRT2),
            (-1, 1, cell * SQRT2, SQRT2),
            (-1, -1, cell * SQRT2, SQRT2),
        ];
        for (qi, &(di, dj, dist, nrm)) in q.iter().enumerate() {
            let (ii, jj) = (i as i64 + di, j as i64 + dj);
            if ii < 0 || jj < 0 || ii >= nx as i64 || jj >= ny as i64 {
                continue;
            }
            let k = f * n + jj as usize * nx + ii as usize;
            if walk[k] == 0 || d[k] == INF {
                continue;
            }
            if qi > 3
                && (walk[(g as i64 + di) as usize] == 0
                    || walk[(g as i64 + dj * nx as i64) as usize] == 0)
            {
                continue;
            }
            let grd = (here as f64 - d[k] as f64) / dist;
            if grd > best_g {
                best_g = grd;
                gx = di as f64 / nrm;
                gy = dj as f64 / nrm;
            }
        }
        self.gx = gx;
        self.gy = gy;
        best_g > 0.0
    }

    fn door_rate(&self, di: usize) -> f64 {
        let d = &self.g.doors[di];
        let mut r = if d.flow_override > 0.0 {
            d.flow_override * d.eff
        } else if !self.use_density_flow {
            self.flow_max * d.eff
        } else {
            specific_flow(
                self.room_density(d.room_a)
                    .max(self.room_density(d.room_b))
                    .max(1.9),
                K_LEVEL,
            ) * d.eff
        };
        if d.wait > 0.0 {
            r = r.min(jround(d.width / 0.6).max(1.0) / d.wait);
        }
        r
    }
    fn link_door_rate(&self, li: usize, up: bool) -> f64 {
        let l = &self.g.links[li];
        let door = if up { &l.bottom } else { &l.top };
        if !self.use_density_flow {
            return self.flow_max * l.frac * door.eff;
        }
        let ri = if up { l.room_bottom } else { l.room_top };
        let dd = self
            .room_density(ri)
            .max((l.occ as f64 / l.area).min(self.dmax_link))
            .max(1.9);
        specific_flow(dd, if up { l.k } else { K_LEVEL }) * door.eff
    }

    fn enter_link(&mut self, i: usize, li: usize, up: bool) -> bool {
        let t = self.t;
        let l = &mut self.g.links[li];
        if l.capacity > 0.0 && l.occ as f64 >= l.capacity {
            return false;
        }
        if l.occ as f64 / l.area >= self.dmax_link {
            return false;
        }
        let door = if up { &l.bottom } else { &l.top };
        if door.tokens < 1.0 {
            return false;
        }
        let capped = !self.gated && l.in_tok.is_some();
        if capped && l.in_tok.unwrap()[if up { 0 } else { 1 }] < 1.0 {
            return false;
        }
        let lanes_n = l.lanes;
        let dir_base = if up { 0 } else { lanes_n };
        let (mut best_lane, mut best_room) = (-1i32, -1f64);
        let (mut k_lo, mut k_hi) = (0usize, lanes_n);
        // counterflow: each direction keeps to its own half of the lanes while people move the other way
        if self.cf_on && (if up { l.n_down } else { l.n_up }) > 0 {
            if lanes_n < 2 {
                return false;
            }
            let half = (lanes_n >> 1).max(1);
            if up {
                k_hi = half;
            } else {
                k_lo = half;
            }
        }
        for k in k_lo..k_hi {
            let head_s = self.lane_head[li][dir_base + k] as f64;
            let room = if head_s >= 1e8 { 1e9 } else { head_s };
            if room > LANE_GAP && room > best_room {
                best_room = room;
                best_lane = k as i32;
            }
        }
        if best_lane < 0 {
            return false;
        }
        let door = if up { &mut l.bottom } else { &mut l.top };
        door.tokens -= 1.0;
        door.count += 1;
        door.last = t;
        if door.first < 0.0 {
            door.first = t;
        }
        if capped {
            if let Some(tok) = l.in_tok.as_mut() {
                tok[if up { 0 } else { 1 }] -= 1.0;
            }
        }
        self.lane_head[li][dir_base + best_lane as usize] = 0.0;
        self.place[i] = 1;
        self.link_of[i] = li as i16;
        self.lane[i] = best_lane as i8;
        self.s_pos[i] = 0.0;
        self.dir_up[i] = up as i8;
        if self.cf_on {
            if up {
                l.n_up += 1;
            } else {
                l.n_down += 1;
            }
        }
        l.occ += 1;
        if l.occ > l.peak {
            l.peak = l.occ;
        }
        if up {
            l.count_up += 1;
        } else {
            l.count_down += 1;
        }
        true
    }
    fn exit_link(&mut self, i: usize) -> bool {
        let li = self.link_of[i] as usize;
        let up = self.dir_up[i] == 1;
        let tokens = if up {
            self.g.links[li].top.tokens
        } else {
            self.g.links[li].bottom.tokens
        };
        if tokens < 1.0 {
            return false;
        }
        let cells = if up {
            &self.g.port_cells[li].1
        } else {
            &self.g.port_cells[li].0
        };
        if cells.is_empty() {
            return false;
        }
        if self.g.sfpe {
            let rr = self.g.room_at[cells[0]];
            if rr >= 0 && self.room_d[rr as usize] as f64 >= self.dmax {
                return false;
            }
        }
        let cells = cells.clone();
        let mut g_pick: i64 = -1;
        let mut tries = 0;
        while tries < 6 && g_pick < 0 {
            let g = cells[(self.rnd.next() * cells.len() as f64) as usize];
            if self.g.walk[g] != 0 {
                g_pick = g as i64;
            }
            tries += 1;
        }
        if g_pick < 0 {
            g_pick = cells[0] as i64;
        }
        let t = self.t;
        let l = &mut self.g.links[li];
        let door = if up { &mut l.top } else { &mut l.bottom };
        door.tokens -= 1.0;
        door.count += 1;
        door.last = t;
        if door.first < 0.0 {
            door.first = t;
        }
        let gp = g_pick as usize;
        let f = gp / self.g.n;
        let c = gp - f * self.g.n;
        let ii = c % self.g.nx;
        let jj = (c - ii) / self.g.nx;
        let (ux, uy) = (l.ux, l.uy);
        let sgn = if up { 1.0 } else { -1.0 };
        let r1 = self.rnd.next();
        self.x[i] = (self.g.x0
            + (ii as f64 + 0.5) * self.g.cell
            + (r1 - 0.5) * self.g.cell * 0.6
            + ux * 0.15 * sgn) as f32;
        let r2 = self.rnd.next();
        self.y[i] = (self.g.y0
            + (jj as f64 + 0.5) * self.g.cell
            + (r2 - 0.5) * self.g.cell * 0.6
            + uy * 0.15 * sgn) as f32;
        self.fl[i] = f as i8;
        self.place[i] = 0;
        self.link_of[i] = -1;
        self.g.links[li].occ -= 1;
        self.vx[i] = 0.0;
        self.vy[i] = 0.0;
        self.landed[i] = 1;
        true
    }
    /// Position of someone on a stair: (x, y, floor, fraction along).
    pub fn link_pos(&self, i: usize) -> (f64, f64, usize, f64) {
        let l = &self.g.links[self.link_of[i] as usize];
        let u = (self.s_pos[i] as f64 / l.length).clamp(0.0, 1.0);
        let up = self.dir_up[i] == 1;
        let (p0, p1) = if up { (l.a, l.b) } else { (l.b, l.a) };
        let f = if u < 0.5 {
            if up {
                l.fa
            } else {
                l.fb
            }
        } else if up {
            l.fb
        } else {
            l.fa
        };
        (
            p0[0] + (p1[0] - p0[0]) * u,
            p0[1] + (p1[1] - p0[1]) * u,
            f,
            u,
        )
    }
    fn retire(&mut self, i: usize, t: f64, ex: i32) {
        self.st[i] = 2;
        self.out_t[i] = t as f32;
        self.out_exit[i] = ex as i16;
        self.out += 1;
        self.last_out = t;
        let r = self.room0[i];
        if r >= 0 {
            let r = r as usize;
            if self.room_left[r] > 0 {
                self.room_left[r] -= 1;
                if self.room_left[r] == 0 {
                    self.room_clear[r] = t;
                }
            }
        }
    }

    pub fn step(&mut self, dt: f64) {
        if self.done {
            return;
        }
        self.t += dt;
        let t = self.t;
        let n = self.n;
        let sfpe = self.g.sfpe;
        self.cur_dt = dt;
        if !self.ext.door_states.is_empty() {
            self.apply_door_states(t);
        }
        let dst = !self.ext.door_states.is_empty();
        // occupancy
        self.room_n.iter_mut().for_each(|v| *v = 0);
        let mut link_occ = vec![0i32; self.g.links.len()];
        for i in 0..n {
            if self.st[i] == 2 {
                continue;
            }
            if self.place[i] == 0 {
                let g = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
                if g >= 0 {
                    let g = g as usize;
                    let ra = self.g.room_at[g];
                    let da = self.g.door_at[g];
                    if ra >= 0 && !(da >= 0 && self.g.doors[da as usize].row_ends) {
                        self.room_n[ra as usize] += 1;
                    }
                }
            } else if self.place[i] == 1 {
                link_occ[self.link_of[i] as usize] += 1;
            }
        }
        for r in 0..self.g.rooms.len() {
            self.room_d[r] = (self.room_n[r] as f64 / self.room_eff[r]) as f32;
        }
        for (k, l) in self.g.links.iter_mut().enumerate() {
            l.occ = link_occ[k];
        }
        // opening budgets
        const OPEN: f64 = 1e9;
        for di in 0..self.g.doors.len() {
            let d = &self.g.doors[di];
            if !self.gated && d.flow_override <= 0.0 && d.wait <= 0.0 {
                self.g.doors[di].tokens = OPEN;
                continue;
            }
            let r = self.door_rate(di);
            let d = &mut self.g.doors[di];
            d.tokens = (r * dt * 2.0).max(1.0).min(d.tokens + r * dt);
        }
        for ei in 0..self.g.exits.len() {
            if !self.gated && self.g.exits[ei].flow_override <= 0.0 {
                self.g.exits[ei].tokens = OPEN;
                continue;
            }
            let r = self.exit_rate(ei);
            let e = &mut self.g.exits[ei];
            e.tokens = (r * dt * 2.0).max(1.0).min(e.tokens + r * dt);
        }
        for li in 0..self.g.links.len() {
            if !self.gated {
                let l = &mut self.g.links[li];
                l.bottom.tokens = OPEN;
                l.top.tokens = OPEN;
                // Steering: entry to a stair or ramp capped at the SFPE maximum specific flow (see engine.js).
                if !(l.speed_const > 0.0) {
                    let r = specific_flow(1.9, l.k) * l.bottom.eff;
                    let tok = l.in_tok.get_or_insert([1.0, 1.0]);
                    for q in tok.iter_mut() {
                        *q = (*q + r * dt).min(2.0);
                    }
                }
                continue;
            }
            let rb = self.link_door_rate(li, true);
            let rt = self.link_door_rate(li, false);
            let l = &mut self.g.links[li];
            l.bottom.tokens = (rb * dt * 2.0).max(1.0).min(l.bottom.tokens + rb * dt);
            l.top.tokens = (rt * dt * 2.0).max(1.0).min(l.top.tokens + rt * dt);
        }
        if t >= self.next_choice && (self.g.exits.len() > 1 || !self.g.lifts.is_empty()) {
            self.reassign(false);
            self.next_choice = t + 1.0;
        }
        // lane heads
        for lh in self.lane_head.iter_mut() {
            lh.iter_mut().for_each(|v| *v = 1e9);
        }
        if self.cf_on {
            for l in self.g.links.iter_mut() {
                l.n_up = 0;
                l.n_down = 0;
            }
        }
        for i in 0..n {
            if self.place[i] != 1 || self.st[i] == 2 {
                continue;
            }
            let li = self.link_of[i] as usize;
            let idx = (if self.dir_up[i] != 0 {
                0
            } else {
                self.g.links[li].lanes
            }) + self.lane[i] as usize;
            if self.s_pos[i] < self.lane_head[li][idx] {
                self.lane_head[li][idx] = self.s_pos[i];
            }
            if self.cf_on {
                if self.dir_up[i] != 0 {
                    self.g.links[li].n_up += 1;
                } else {
                    self.g.links[li].n_down += 1;
                }
            }
        }
        // spatial hash
        if !sfpe || self.sfpe_line {
            self.head.iter_mut().for_each(|v| *v = -1);
            for i in 0..n {
                if self.st[i] == 2 || self.place[i] != 0 {
                    continue;
                }
                let b = self.fl[i] as usize * self.hx * self.hy
                    + ((self.y[i] as f64 - self.g.y0) / self.hs).floor() as usize * self.hx
                    + ((self.x[i] as f64 - self.g.x0) / self.hs).floor() as usize;
                self.next[i] = self.head[b];
                self.head[b] = i as i32;
            }
        }
        let relax = (dt / 0.25).min(1.0);
        // people on links
        self.landed.iter_mut().for_each(|v| *v = 0);
        let mut order: Vec<usize> = (0..n)
            .filter(|&i| self.place[i] == 1 && self.st[i] != 2)
            .collect();
        order.sort_by(|&p, &q| {
            let d = self.s_pos[q] as f64 - self.s_pos[p] as f64;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut lane_front: std::collections::HashMap<usize, f64> = Default::default();
        for i in order {
            let li = self.link_of[i] as usize;
            let (lanes, speed_const, frac, speed_mod, width, length, rise, lane_scale) = {
                let l = &self.g.links[li];
                (
                    l.lanes,
                    l.speed_const,
                    l.frac,
                    l.speed_mod,
                    l.width,
                    l.length,
                    l.rise,
                    l.lane_scale,
                )
            };
            let walks_on = self
                .profs
                .get(self.prof[i] as usize)
                .map(|p| p.walk_escalator)
                .unwrap_or(false);
            let key = li * 32 + if self.dir_up[i] != 0 { 0 } else { 16 } + self.lane[i] as usize;
            let ahead = lane_front.get(&key).copied();
            let sp_i = self.s_pos[i] as f64;
            let gap = match ahead {
                None => f64::INFINITY,
                Some(a) => LANE_GAP.max(a - sp_i),
            };
            let dd = if gap == f64::INFINITY {
                0.0
            } else {
                1.0 / (LANE_W * gap)
            };
            let v0 = self.v0[i] as f64;
            let v = if speed_const > 0.0 {
                if walks_on {
                    speed_const + v0 * frac * density_fraction(dd, self.min_frac)
                } else {
                    speed_const
                }
            } else if sfpe {
                v0 * frac * speed_mod * density_fraction(dd, self.min_frac)
            } else {
                let mut df = match ahead {
                    None => 0.0,
                    Some(a) => fruin_d(a - sp_i, 0.0),
                };
                let lw = ((width - 2.0 * BL_STEER) / (lanes.max(1) as f64)).max(0.3); // engine.js: the steering constant BL (0.15) shadows the boundary layer here
                for dl in [-1i64, 1] {
                    let ln = self.lane[i] as i64 + dl;
                    if ln < 0 || ln >= lanes as i64 {
                        continue;
                    }
                    let k2 = li * 32 + if self.dir_up[i] != 0 { 0 } else { 16 } + ln as usize;
                    if let Some(a2) = lane_front.get(&k2).copied() {
                        if a2 >= sp_i {
                            let d2 = fruin_d(a2 - sp_i, lw);
                            if d2 > df {
                                df = d2;
                            }
                        }
                    }
                }
                let vfree = v0 * frac * speed_mod * density_fraction(df, self.min_frac);
                let vgap = match ahead {
                    None => vfree,
                    Some(a) => {
                        (a - sp_i - 2.0 * self.rad[i] as f64 - COMFORT).max(0.0)
                            / (HEADWAY_T * lane_scale)
                    }
                };
                vfree
                    .min(vgap)
                    .min(self.sp[i] as f64 * v0 + vfree * dt / ACCEL_T)
            };
            let v = if self.vmul[i] != 1.0 {
                v * self.vmul[i] as f64
            } else {
                v
            };
            let mut s2 = sp_i + v * dt;
            if let Some(a) = ahead {
                if s2 > a - LANE_GAP {
                    s2 = sp_i.max(a - LANE_GAP);
                }
            }
            if s2 > length {
                s2 = length;
            }
            let moved = s2 - sp_i;
            self.trav[i] = (self.trav[i] as f64 + moved) as f32;
            if rise != 0.0 {
                self.climb[i] = (self.climb[i] as f64 + moved * rise.abs() / length) as f32;
            }
            self.s_pos[i] = s2 as f32;
            self.sp[i] = (v / v0) as f32;
            lane_front.insert(key, s2);
            if s2 >= length - 1e-6 && self.exit_link(i) {
                continue;
            }
        }
        // people on a floor
        for i in 0..n {
            if self.st[i] == 2 || self.place[i] == 1 || self.place[i] == 3 || self.landed[i] != 0 {
                continue;
            }
            if self.place[i] >= 4 {
                // 4 being carried, 5 not arrived yet
                if self.place[i] == 5 && t >= self.start[i] as f64 {
                    self.place[i] = 0;
                    self.st[i] = 1;
                } else {
                    continue;
                }
            }
            if self.st[i] == 0 {
                if t >= self.start[i] as f64 {
                    self.st[i] = 1;
                } else {
                    continue;
                }
            }
            if self.parked[i] != 0 {
                self.vx[i] = 0.0;
                self.vy[i] = 0.0;
                self.sp[i] = 0.0;
                continue;
            }
            if self.place[i] == 2 {
                self.wait_t[i] = (self.wait_t[i] as f64 + dt) as f32;
                self.sp[i] = 0.0;
                continue;
            }
            let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
            let g = self.cell_of(self.fl[i] as usize, xi, yi);
            if g < 0 {
                if dst && self.shut_out(i) {
                    continue;
                }
                if self.carry[i] >= 0 {
                    self.leave_at(i, t, -1);
                } else {
                    self.retire(i, t, -1);
                }
                continue;
            }
            let g = g as usize;
            // drifted into the mouth of a closed exit
            if dst
                && self.g.exit_at[g] >= 0
                && self.g.room_at[g] < 0
                && self.ex_closed[self.g.exit_at[g] as usize] != 0
                && self.carry[i] < 0
            {
                self.step_back_in(i);
                self.vx[i] = 0.0;
                self.vy[i] = 0.0;
                self.sp[i] = 0.0;
                continue;
            }
            if !sfpe && self.g.walk[g] == 0 && self.g.room_at[g] < 0 {
                if dst && self.shut_out(i) {
                    continue;
                }
                if self.carry[i] >= 0 {
                    self.leave_at(i, t, -1);
                } else {
                    self.retire(i, t, -1);
                }
                continue;
            }
            let mut gk = 0;
            if self.has_ext {
                gk = self.goal_step(i, g, t);
                if gk < 0 {
                    if gk == -1 {
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                    }
                    continue;
                }
                if let Some(ms) = self.members.get(&i) {
                    // a group leader waits for anyone more than 3 m behind
                    let far = ms.iter().any(|&j| {
                        let (dx, dy) = (
                            self.x[j] as f64 - self.x[i] as f64,
                            self.y[j] as f64 - self.y[i] as f64,
                        );
                        self.st[j] != 2
                            && self.place[j] == 0
                            && self.fl[j] == self.fl[i]
                            && dx * dx + dy * dy > 9.0
                    });
                    if far {
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                        continue;
                    }
                }
            }
            let rd = if gk == 1 {
                self.rf[i].expect("goal field")
            } else if gk == 2 {
                FRef::Exit(0, 0) // not used: the person walks straight to a point
            } else {
                self.route_field(i, g)
            };
            if gk == 2 {
                self.pin_t[i] = 0.0;
            } else if sfpe {
                if hypot(xi - self.pin_x[i] as f64, yi - self.pin_y[i] as f64) > 0.1 {
                    self.pin_x[i] = self.x[i];
                    self.pin_y[i] = self.y[i];
                    self.pin_t[i] = 0.0;
                } else {
                    self.pin_t[i] = (self.pin_t[i] as f64 + dt) as f32;
                }
            } else {
                // Steering: "blocked" means no progress along the route, not no movement (see engine.js).
                let pd = rd;
                let d_now = self.field_at(pd, self.fl[i] as usize, xi, yi, g);
                if self.pin_f[i] != Some(pd) {
                    self.pin_f[i] = Some(pd);
                    self.pin_d[i] = d_now as f32;
                    self.pin_t[i] = 0.0;
                } else if d_now < self.pin_d[i] as f64 - 0.1 / self.g.ref_speed {
                    self.pin_d[i] = d_now as f32;
                    self.pin_t[i] = 0.0;
                } else {
                    self.pin_t[i] = (self.pin_t[i] as f64 + dt) as f32;
                }
            }
            let ex = self.g.exit_at[g];
            if ex >= 0 && gk == 0 && (!self.has_ext || self.exit_ok(i, ex as usize)) {
                let exu = ex as usize;
                let ok = sfpe
                    || self.g.room_at[g] < 0
                    || (line_dist(&self.g.exits[exu], xi, yi) < 0.1
                        && (self.pin_t[i] as f64 > SQUEEZE_T
                            || fits(&self.g.exits[exu], xi, yi, self.rad[i] as f64 * MIN_SQUEEZE)));
                if ok {
                    if self.g.exits[exu].tokens >= 1.0 {
                        let e = &mut self.g.exits[exu];
                        e.tokens -= 1.0;
                        e.count += 1;
                        e.last = t;
                        if e.first < 0.0 {
                            e.first = t;
                        }
                        if self.carry[i] >= 0 {
                            if self.leave_at(i, t, ex as i32) {
                                self.g.exits[exu].count += 1;
                            }
                        } else {
                            self.retire(i, t, ex as i32);
                        }
                    } else {
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                    }
                    continue;
                }
            }
            let ev = self.g.elev_at[g];
            if ev >= 0 && self.elev_of[i] == ev && gk == 0 {
                let evu = ev as usize;
                if let Some(si) = self.g.lifts[evu]
                    .served
                    .iter()
                    .position(|&q| q == self.fl[i] as usize)
                {
                    self.place[i] = 2;
                    self.g.lifts[evu].queue[si].push_back(i);
                    self.sp[i] = 0.0;
                    continue;
                }
            }
            let rf = rd;
            let port = self.g.port_at[g];
            if port != 0 && gk != 2 {
                let li = port.unsigned_abs() as usize - 1;
                let up = port > 0;
                let l = &self.g.links[li];
                let allowed = if up { l.oneway >= 0 } else { l.oneway <= 0 };
                let df = self.fld(rf);
                let far = if up {
                    &self.g.port_cells[li].1
                } else {
                    &self.g.port_cells[li].0
                };
                let mut best_far = INF;
                for &q in far {
                    if df[q] < best_far {
                        best_far = df[q];
                    }
                }
                if allowed && best_far < df[g] {
                    if self.enter_link(i, li, up) {
                        continue;
                    }
                    self.sp[i] = 0.0;
                    self.vx[i] = 0.0;
                    self.vy[i] = 0.0;
                    continue;
                }
            }
            let (dx, dy);
            if gk == 2 {
                let (tx, ty) = (self.tg_x[i] as f64 - xi, self.tg_y[i] as f64 - yi);
                let tl = hypot(tx, ty);
                if tl < 0.05 {
                    self.vx[i] = 0.0;
                    self.vy[i] = 0.0;
                    self.sp[i] = 0.0;
                    continue;
                }
                dx = tx / tl;
                dy = ty / tl;
            } else if !sfpe
                && self.g.exit_at[g] >= 0
                && gk == 0
                && (!self.has_ext || self.exit_ok(i, self.g.exit_at[g] as usize))
            {
                let eix = self.g.exit_at[g] as usize;
                let o = &self.g.exits[eix];
                let (ux, uy) = (o.b[0] - o.a[0], o.b[1] - o.a[1]);
                let mut l = hypot(ux, uy);
                if l == 0.0 {
                    l = 1.0;
                }
                let m = (self.rad[i] as f64 * MIN_SQUEEZE).min(l / 2.0);
                let s_raw = ((xi - o.a[0]) * ux + (yi - o.a[1]) * uy) / l;
                let s2 = m.max((l - m).min(s_raw));
                let nrm = ((xi - o.a[0]) * uy - (yi - o.a[1]) * ux) / l;
                let back = if (s_raw - s2).abs() > 0.02 {
                    (self.rad[i] as f64 + 0.05).max(nrm.abs())
                        * js_sign(if nrm == 0.0 { 1.0 } else { nrm })
                } else {
                    0.0
                };
                let tx = o.a[0] + ux / l * s2 + uy / l * back - xi;
                let ty = o.a[1] + uy / l * s2 - ux / l * back - yi;
                let tl = hypot(tx, ty);
                if tl < 1e-6 && back == 0.0 {
                    let e = &mut self.g.exits[eix];
                    e.count += 1;
                    e.last = t;
                    if e.first < 0.0 {
                        e.first = t;
                    }
                    if self.carry[i] >= 0 {
                        if self.leave_at(i, t, eix as i32) {
                            self.g.exits[eix].count += 1;
                        }
                    } else {
                        self.retire(i, t, eix as i32);
                    }
                    continue;
                }
                dx = tx / tl;
                dy = ty / tl;
            } else {
                if !self.dir_at(rf, g) {
                    self.sp[i] = 0.0;
                    self.vx[i] = 0.0;
                    self.vy[i] = 0.0;
                    continue;
                }
                let (mut ddx, mut ddy) = (self.gx, self.gy);
                if !sfpe {
                    if self.look_ahead(i, rf, g) {
                        ddx = self.gx;
                        ddy = self.gy;
                    }
                    let pc = self.next_portal(rf, g);
                    if pc > 1 {
                        let is_exit = pc & 1 == 0;
                        let idx = if is_exit {
                            ((pc - 2) >> 1) as usize
                        } else {
                            ((pc - 3) >> 1) as usize
                        };
                        self.gx = ddx;
                        self.gy = ddy;
                        self.portal_seek(i, idx, is_exit, rf);
                        ddx = self.gx;
                        ddy = self.gy;
                    }
                    let (sx, sy) = (self.seek_x[i] as f64, self.seek_y[i] as f64);
                    if ddx * sx + ddy * sy < 0.0 && t - (self.seek_t[i] as f64) < PERSIST_T {
                        ddx = sx;
                        ddy = sy;
                    } else {
                        if ddx * sx + ddy * sy < 0.5 {
                            self.seek_t[i] = t as f32;
                        }
                        self.seek_x[i] = ddx as f32;
                        self.seek_y[i] = ddy as f32;
                    }
                }
                dx = ddx;
                dy = ddy;
            }
            let ri = self.g.room_at[g] as i32;
            let sm = if ri >= 0 {
                self.g.rooms[ri as usize].speed_mod
            } else {
                1.0
            };
            if self.sfpe_line {
                let mut by: i64 = -1;
                let bx = ((xi - self.g.x0) / self.hs).floor() as i64;
                let byy = ((yi - self.g.y0) / self.hs).floor() as i64;
                let base = self.fl[i] as usize * self.hx * self.hy;
                let field = self.fld(rf).clone();
                let dg = field[g];
                'outer: for q in -1i64..=1 {
                    for r2 in -1i64..=1 {
                        let (cx, cy) = (bx + r2, byy + q);
                        if cx < 0 || cy < 0 || cx >= self.hx as i64 || cy >= self.hy as i64 {
                            continue;
                        }
                        let mut j = self.head[base + cy as usize * self.hx + cx as usize];
                        while j >= 0 {
                            let ju = j as usize;
                            let nextj = self.next[ju];
                            if ju == i || self.st[ju] == 2 || self.place[ju] != 0 {
                                j = nextj;
                                continue;
                            }
                            let ddx = self.x[ju] as f64 - xi;
                            let ddy = self.y[ju] as f64 - yi;
                            let lim = 0.85 * (self.rad[i] as f64 + self.rad[ju] as f64);
                            let d2 = ddx * ddx + ddy * ddy;
                            if d2 > lim * lim {
                                j = nextj;
                                continue;
                            }
                            let mut dd = d2.sqrt();
                            if dd == 0.0 {
                                dd = 1e-6;
                            }
                            if ddx * dx + ddy * dy < 0.5 * dd {
                                j = nextj;
                                continue;
                            }
                            let cj = self.cell_of(
                                self.fl[ju] as usize,
                                self.x[ju] as f64,
                                self.y[ju] as f64,
                            );
                            if cj < 0 || !(field[cj as usize] < dg) {
                                j = nextj;
                                continue;
                            }
                            if self.block_by[ju] == i as i32 && i < ju {
                                j = nextj;
                                continue;
                            }
                            if (self.vx[ju] as f64) * dx + (self.vy[ju] as f64) * dy < 0.0 {
                                j = nextj;
                                continue;
                            }
                            by = ju as i64;
                            break 'outer;
                        }
                    }
                }
                self.block_by[i] = by as i32;
                if by >= 0 {
                    self.block_t[i] = (self.block_t[i] as f64 + dt) as f32;
                    if (self.block_t[i] as f64) < LINE_GIVE_T {
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                        continue;
                    }
                } else {
                    self.block_t[i] = 0.0;
                }
            }
            if sfpe || (gk == 2 && self.q_in[i] != 0) {
                // steering: someone in a line, or called forward from it, steps straight to their spot
                let vmax = self.v0[i] as f64
                    * (if sfpe {
                        density_fraction(self.room_density(ri), self.min_frac)
                    } else {
                        1.0
                    })
                    * sm
                    * self.vmul[i] as f64;
                self.vx[i] = (self.vx[i] as f64 + (vmax * dx - self.vx[i] as f64) * relax) as f32;
                self.vy[i] = (self.vy[i] as f64 + (vmax * dy - self.vy[i] as f64) * relax) as f32;
                let (nx2, ny2) = (
                    self.x[i] as f64 + self.vx[i] as f64 * dt,
                    self.y[i] as f64 + self.vy[i] as f64 * dt,
                );
                if !self.mv(i, nx2, ny2, t) {
                    self.vx[i] = (self.vx[i] as f64 * 0.5) as f32;
                    self.vy[i] = (self.vy[i] as f64 * 0.5) as f32;
                }
            } else {
                self.steer_step(
                    i,
                    dx,
                    dy,
                    self.v0[i] as f64 * sm * self.vmul[i] as f64,
                    dt,
                    t,
                );
            }
            self.sp[i] = (hypot(self.vx[i] as f64, self.vy[i] as f64) / self.v0[i] as f64) as f32;
        }
        if !sfpe {
            self.resolve_overlaps(t);
        }
        if self.has_ext {
            // a person being moved goes with their helper
            for k in 0..self.clients.len() {
                let c = self.clients[k];
                let h = self.carried_by[c];
                if h < 0 || self.st[c] == 2 {
                    continue;
                }
                let h = h as usize;
                let (mut px, mut py, mut pf) = (self.x[h] as f64, self.y[h] as f64, self.fl[h]);
                if self.place[h] == 1 {
                    let q = self.link_pos(h);
                    px = q.0;
                    py = q.1;
                    pf = q.2 as i8;
                }
                let vl = hypot(self.vx[h] as f64, self.vy[h] as f64);
                let off = self.rad[h] as f64 + 0.1;
                self.x[c] = (px
                    + if vl > 0.05 {
                        self.vx[h] as f64 / vl * off
                    } else {
                        0.0
                    }) as f32;
                self.y[c] = (py
                    + if vl > 0.05 {
                        self.vy[h] as f64 / vl * off
                    } else {
                        0.0
                    }) as f32;
                self.fl[c] = pf;
            }
            if self.smoke.is_some() && t >= self.next_smoke {
                self.smoke_step(t);
                self.next_smoke = t + 0.25;
            }
            if self.spread_r > 0.0 && t >= self.next_aware {
                self.spread_awareness(t);
                self.next_aware = t + 1.0;
            }
            if !self.ext.triggers.is_empty() && t >= self.next_trig {
                self.step_triggers(t);
                self.next_trig = t + 0.5;
            }
        }
        for i in 0..n {
            if self.st[i] == 1
                && (self.sp[i] as f64) < 0.25
                && self.parked[i] == 0
                && self.place[i] != 4
            {
                self.q_t[i] = (self.q_t[i] as f64 + dt) as f32;
            }
        }
        self.step_lifts(dt);
        // measurement regions
        if !self.g.regions.is_empty() {
            for ri in 0..self.g.regions.len() {
                let mut c = 0;
                {
                    let rg = &self.g.regions[ri];
                    for i in 0..n {
                        if self.st[i] != 2
                            && self.place[i] == 0
                            && self.fl[i] as usize == rg.floor
                            && point_in_poly(self.x[i] as f64, self.y[i] as f64, &rg.pts)
                        {
                            c += 1;
                        }
                    }
                }
                let rg = &mut self.g.regions[ri];
                let d = c as f64 / rg.area.max(0.5);
                if d > rg.peak {
                    rg.peak = d;
                }
                if rg.series.len() < 4000 {
                    rg.series.push(d);
                }
            }
        }
        for d in self.g.doors.iter_mut() {
            if d.count > d.peak {
                d.peak = d.count;
            }
        }
        while t >= self.next_sample {
            self.curve.push(self.out);
            self.next_sample += 1.0;
            self.sample_hist(false);
        }
        if t >= self.next_rec && self.history.len() < 2200 {
            let mut fr: Frame = Vec::with_capacity(n);
            for i in 0..n {
                if self.st[i] == 2 || self.place[i] == 5 {
                    fr.push(None);
                    continue;
                }
                let (mut px, mut py, mut pf) =
                    (self.x[i] as f64, self.y[i] as f64, self.fl[i] as usize);
                if self.place[i] == 1 {
                    let q = self.link_pos(i);
                    px = q.0;
                    py = q.1;
                    pf = q.2;
                }
                let spd = if self.st[i] == 0 {
                    255
                } else {
                    (self.sp[i] as f64 * 100.0).clamp(0.0, 254.0) as u8
                };
                fr.push(Some((px as f32, py as f32, pf as u8, self.place[i], spd)));
            }
            self.history.push((t, fr));
            self.next_rec = t + 1.0;
        }
        if self.out + self.parked_n + self.stuck >= n {
            self.done = true;
            self.curve.push(self.out);
            self.sample_hist(true);
        } else if t - self
            .last_out
            .max(self.last_park)
            .max(self.max_start)
            .max(self.hold_until)
            .max(self.last_serve)
            > 240.0
        {
            self.done = true;
            self.stalled = true;
        }
    }

    // ----------------------------------------------------------------------- steering --
    fn wd_at(&self, f: usize, px: f64, py: f64) -> f64 {
        let g = &self.g;
        let c0 = self.cell_of(f, px, py);
        if c0 < 0 || g.walk[c0 as usize] == 0 {
            return 0.0;
        }
        let gx2 = (px - g.x0) / g.cell - 0.5;
        let gy2 = (py - g.y0) / g.cell - 0.5;
        let i0 = gx2.floor();
        let j0 = gy2.floor();
        let (fx2, fy2) = (gx2 - i0, gy2 - j0);
        let base = f * g.n;
        let (mut sum, mut wsum) = (0.0, 0.0);
        for dj in 0..2 {
            for di in 0..2 {
                let ii = i0 as i64 + di;
                let jj = j0 as i64 + dj;
                let w = (if di == 1 { fx2 } else { 1.0 - fx2 })
                    * (if dj == 1 { fy2 } else { 1.0 - fy2 });
                let v = if ii < 0 || jj < 0 || ii >= g.nx as i64 || jj >= g.ny as i64 {
                    0.0
                } else {
                    let k = base + jj as usize * g.nx + ii as usize;
                    if g.walk[k] != 0 {
                        g.wd[k] as f64
                    } else {
                        0.0
                    }
                };
                sum += w * v;
                wsum += w;
            }
        }
        let d = sum / (if wsum == 0.0 { 1.0 } else { wsum }) + g.cell * 0.5;
        if d > 0.0 {
            d
        } else {
            0.0
        }
    }
    fn goal_at(&self, f: usize, px: f64, py: f64) -> bool {
        let c = self.cell_of(f, px, py);
        if c >= 0 {
            let c = c as usize;
            if self.g.exit_at[c] >= 0 || self.g.port_at[c] != 0 || self.g.elev_at[c] >= 0 {
                return true;
            }
        }
        for o in &self.g.exits {
            if o.floor != f {
                continue;
            }
            let (ax, ay) = (o.a[0], o.a[1]);
            let (ux, uy) = (o.b[0] - ax, o.b[1] - ay);
            let l2 = ux * ux + uy * uy;
            if l2 < 1e-9 {
                continue;
            }
            let tt = ((px - ax) * ux + (py - ay) * uy) / l2;
            if !(0.0..=1.0).contains(&tt) {
                continue;
            }
            let (dx2, dy2) = (px - ax - ux * tt, py - ay - uy * tt);
            if dx2 * dx2 + dy2 * dy2 < 0.09 {
                return true;
            }
        }
        false
    }
    fn gather_near(&mut self, i: usize) {
        let bi = ((self.x[i] as f64 - self.g.x0) / self.hs).floor() as i64;
        let bj = ((self.y[i] as f64 - self.g.y0) / self.hs).floor() as i64;
        let fb = self.fl[i] as usize * self.hx * self.hy;
        let mut c = 0;
        for jj in bj - 3..=bj + 3 {
            if jj < 0 || jj >= self.hy as i64 {
                continue;
            }
            for ii in bi - 3..=bi + 3 {
                if ii < 0 || ii >= self.hx as i64 {
                    continue;
                }
                let mut k = self.head[fb + jj as usize * self.hx + ii as usize];
                while k >= 0 && c < 256 {
                    let ku = k as usize;
                    let nk = self.next[ku];
                    if ku == i
                        || self.st[ku] != 1
                        || self.place[ku] != 0
                        || self.fl[ku] != self.fl[i]
                    {
                        k = nk;
                        continue;
                    }
                    let ex2 = self.x[ku] as f64 - self.x[i] as f64;
                    let ey2 = self.y[ku] as f64 - self.y[i] as f64;
                    if ex2 * ex2 + ey2 * ey2 > 9.0 {
                        k = nk;
                        continue;
                    }
                    self.nbr.x[c] = self.x[ku] as f64;
                    self.nbr.y[c] = self.y[ku] as f64;
                    self.nbr.vx[c] = self.vx[ku] as f64;
                    self.nbr.vy[c] = self.vy[ku] as f64;
                    self.nbr.r[c] = self.rad[ku] as f64
                        * if self.pin_t[ku] as f64 > SQUEEZE_T {
                            SQUEEZE
                        } else {
                            1.0
                        };
                    c += 1;
                    k = nk;
                }
            }
        }
        self.nbr.n = c;
    }
    fn local_density(&self, px: f64, py: f64, ux: f64, uy: f64, pred: f64) -> f64 {
        let mut d = 0.0;
        let nb = &self.nbr;
        for q in 0..nb.n {
            let kx = nb.x[q] + nb.vx[q] * pred - px;
            let ky = nb.y[q] + nb.vy[q] * pred - py;
            let lx = kx * ux + ky * uy;
            if !(0.0..=2.5).contains(&lx) {
                continue;
            }
            let ly = kx * uy - ky * ux;
            if !(-2.0..=2.0).contains(&ly) {
                continue;
            }
            let v = fruin_d(lx, ly);
            if v > d {
                d = v;
            }
        }
        d
    }
    fn occ_collision(&self, i: usize, ux: f64, uy: f64, v: f64, horizon: f64) -> f64 {
        let mut best = f64::INFINITY;
        if v <= 1e-6 {
            return best;
        }
        let ri = self.rad[i] as f64
            * if self.pin_t[i] as f64 > SQUEEZE_T {
                SQUEEZE
            } else {
                1.0
            };
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        let nb = &self.nbr;
        for q in 0..nb.n {
            let (px, py) = (nb.x[q] - xi, nb.y[q] - yi);
            let (wx, wy) = (v * ux - nb.vx[q], v * uy - nb.vy[q]);
            let bq = px * wx + py * wy;
            if bq <= 0.0 {
                continue;
            }
            let d2 = px * px + py * py;
            let r = (ri + nb.r[q]).min(d2.sqrt() * 0.98);
            let c = d2 - r * r;
            let aq = wx * wx + wy * wy;
            if aq < 1e-12 {
                continue;
            }
            let disc = bq * bq - aq * c;
            if disc < 0.0 {
                continue;
            }
            let dcol = v * (bq - disc.sqrt()) / aq;
            if dcol < best && dcol <= horizon {
                best = dcol;
            }
        }
        best
    }
    fn wall_collision(&self, i: usize, ux: f64, uy: f64, horizon: f64) -> Option<(f64, f64, f64)> {
        let f = self.fl[i] as usize;
        let r = self.rad[i] as f64
            * if self.pin_t[i] as f64 > SQUEEZE_T {
                MIN_SQUEEZE
            } else {
                1.0
            };
        let h = self.g.cell * 0.5;
        let mut s = 0.0;
        while s <= horizon + 1e-9 {
            let px = self.x[i] as f64 + ux * s;
            let py = self.y[i] as f64 + uy * s;
            if self.goal_at(f, px, py) {
                return None;
            }
            let w0 = self.wd_at(f, px, py);
            if w0 < r {
                let gx2 = self.wd_at(f, px + h, py) - self.wd_at(f, px - h, py);
                let gy2 = self.wd_at(f, px, py + h) - self.wd_at(f, px, py - h);
                if s == 0.0 && gx2 * ux + gy2 * uy >= 0.0 {
                    return None;
                }
                let mut gl = hypot(gx2, gy2);
                if gl == 0.0 {
                    gl = 1.0;
                }
                return Some((s, -gy2 / gl, gx2 / gl));
            }
            s += h.max(w0 - r);
        }
        None
    }
    fn pass_cost(&self, i: usize, ux: f64, uy: f64, vmax: f64, range: f64) -> f64 {
        let (mut best, mut vo) = (f64::INFINITY, 0.0);
        let ri = self.rad[i] as f64;
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        let nb = &self.nbr;
        for q in 0..nb.n {
            let (px, py) = (nb.x[q] - xi, nb.y[q] - yi);
            let along = px * ux + py * uy;
            if along <= 0.0 {
                continue;
            }
            let lat = (px * uy - py * ux).abs();
            let r = ri + nb.r[q];
            if lat >= r {
                continue;
            }
            let d = along - (r * r - lat * lat).sqrt();
            if d < best && d <= range {
                best = d;
                vo = hypot(nb.vx[q], nb.vy[q]);
            }
        }
        if best == f64::INFINITY {
            return 0.0;
        }
        (1.0 - vo / vmax).clamp(0.0, 1.0)
    }
    #[allow(clippy::too_many_arguments)]
    fn corner_cost(
        &self,
        i: usize,
        ux: f64,
        uy: f64,
        v: f64,
        dmin: f64,
        dmax: f64,
        dx: f64,
        dy: f64,
        flx: f64,
        fly: f64,
    ) -> f64 {
        let (xi, yi, ri) = (self.x[i] as f64, self.y[i] as f64, self.rad[i] as f64);
        let mut best = f64::INFINITY;
        let nb = &self.nbr;
        if v > 1e-6 {
            for q in 0..nb.n {
                let sv = hypot(nb.vx[q], nb.vy[q]);
                let hx2 = if sv > 1e-3 { nb.vx[q] / sv } else { 0.0 };
                let hy2 = if sv > 1e-3 { nb.vy[q] / sv } else { 0.0 };
                let rq = nb.r[q] * 1.5;
                let px = nb.x[q] + hx2 * 1.5 * nb.r[q] - xi;
                let py = nb.y[q] + hy2 * 1.5 * nb.r[q] - yi;
                let (wx, wy) = (v * ux - nb.vx[q], v * uy - nb.vy[q]);
                let bq = px * wx + py * wy;
                if bq <= 0.0 {
                    continue;
                }
                let d2 = px * px + py * py;
                let r = (ri + rq).min(d2.sqrt() * 0.98);
                let c = d2 - r * r;
                let aq = wx * wx + wy * wy;
                if aq < 1e-12 {
                    continue;
                }
                let disc = bq * bq - aq * c;
                if disc < 0.0 {
                    continue;
                }
                let dc = v * (bq - disc.sqrt()) / aq;
                if dc < best && dc <= dmax {
                    best = dc;
                }
            }
        }
        if best < f64::INFINITY {
            let cc = 1.0 - (best - dmin) / (dmax - dmin).max(1e-6);
            return cc.clamp(0.0, 1.0);
        }
        if ux * dx + uy * dy < 0.5 && (flx != 0.0 || fly != 0.0) && ux * flx + uy * fly < 0.0 {
            return 1.0;
        }
        0.0
    }
    fn steer_step(&mut self, i: usize, dx: f64, dy: f64, vmax: f64, dt: f64, t: f64) {
        let (cvx, cvy) = (self.vx[i] as f64, self.vy[i] as f64);
        let cur = hypot(cvx, cvy);
        let (fx, fy) = if cur > 1e-3 {
            (cvx / cur, cvy / cur)
        } else {
            (dx, dy)
        };
        self.gather_near(i);
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        let vp = vmax * density_fraction(self.local_density(xi, yi, fx, fy, 0.0), self.min_frac);
        let af = self.v0[i] as f64 / ACCEL_T;
        let ab = 2.0 * af;
        let ar = 1.5 * af;
        let ao_min = D_SEP + cur * cur / (2.0 * ab);
        let ao_max = ao_min + (vp * vp / (2.0 * ab)).max(cur * T_CR);
        let aw_min = cur * cur / (2.0 * ab);
        let aw_max = aw_min + (vp * vp / (2.0 * ab)).max(cur * T_CRW);
        let (mut flx, mut fly) = (0.0, 0.0);
        for q in 0..self.nbr.n {
            let sv = hypot(self.nbr.vx[q], self.nbr.vy[q]);
            if sv > 1e-3 && (self.nbr.x[q] - xi) * dx + (self.nbr.y[q] - yi) * dy > 0.0 {
                flx += self.nbr.vx[q] / sv;
                fly += self.nbr.vy[q] / sv;
            }
        }
        let pass = self.pin_t[i] as f64 > FREE_PASS_T;
        let slow = cur < SLOW_F * vp;
        let nd = if slow { 8 } else { 11 };
        let step = if slow { PI / 4.0 } else { PI / 12.0 };
        let (mut best_c, mut bux, mut buy, mut b_free) = (f64::INFINITY, 0.0, 0.0, 0.0);
        let f = self.fl[i] as usize;
        for k in 0..nd {
            let th = if slow {
                (if k <= 4 { k as f64 } else { 4.0 - k as f64 }) * step
            } else if k == 0 {
                0.0
            } else {
                (if k & 1 == 1 { 1.0 } else { -1.0 }) * ((k as f64) / 2.0).ceil() * step
            };
            let (ca, sa) = (th.cos(), th.sin());
            let ux = dx * ca - dy * sa;
            let uy = dx * sa + dy * ca;
            let mut c = W_SEEK * th.abs() / (2.0 * PI)
                + if cur > 1e-3 {
                    1e-3 * (1.0 - (ux * cvx + uy * cvy) / cur)
                } else {
                    0.0
                };
            let d_occ = self.occ_collision(i, ux, uy, vp, ao_max);
            let mut cao = 0.0;
            if d_occ < f64::INFINITY {
                cao = (1.0 - (d_occ - ao_min) / (ao_max - ao_min).max(1e-6)).clamp(0.0, 1.0);
            }
            if pass {
                cao = 0.0;
            }
            c += W_AO * cao;
            let w = self.wall_collision(i, ux, uy, aw_max);
            let mut caw = 0.0;
            if let Some((wd, tx, ty)) = w {
                let cw = (1.0 - (wd - aw_min) / (aw_max - aw_min).max(1e-6)).clamp(0.0, 1.0);
                let (mut sx, mut sy) = (tx, ty);
                if sx * ux + sy * uy < 0.0 {
                    sx = -sx;
                    sy = -sy;
                }
                caw = if sx * dx + sy * dy <= 0.0 {
                    1.0
                } else {
                    cw * (1.0 - (sx * ux + sy * uy))
                };
                caw = caw.clamp(0.0, 1.0);
            }
            c += W_AW * caw;
            c += W_PASS * self.pass_cost(i, ux, uy, vmax, ao_max)
                + W_CNR * self.corner_cost(i, ux, uy, vp, ao_min, ao_max, dx, dy, flx, fly);
            if c >= best_c {
                continue;
            }
            let qx = xi + ux * vp * STEER_INT;
            let qy = yi + uy * vp * STEER_INT;
            let vpred = vmax
                * density_fraction(self.local_density(qx, qy, ux, uy, STEER_INT), self.min_frac);
            c += W_SSEP * (1.0 - (vpred / vmax) * (vpred / vmax));
            let mut cws = 0.0;
            if !self.goal_at(f, qx, qy) {
                let hh = self.g.cell * 0.5;
                let wgx = self.wd_at(f, qx + hh, qy) - self.wd_at(f, qx - hh, qy);
                let wgy = self.wd_at(f, qx, qy + hh) - self.wd_at(f, qx, qy - hh);
                if wgx * ux + wgy * uy <= 0.0 {
                    cws = (1.0
                        - (self.wd_at(f, qx, qy) - self.rad[i] as f64 - BL_STEER) / BL_STEER)
                        .clamp(0.0, 1.25);
                }
            }
            if !pass {
                c += W_SWSEP * cws;
            }
            if c < best_c {
                best_c = c;
                bux = ux;
                buy = uy;
                b_free = d_occ.min(w.map(|q| q.0).unwrap_or(f64::INFINITY));
            }
        }
        {
            let vh = vmax
                * density_fraction(self.local_density(xi, yi, fx, fy, STEER_INT), self.min_frac);
            let cws = if self.goal_at(f, xi, yi) {
                0.0
            } else {
                1.0 - (self.wd_at(f, xi, yi) - self.rad[i] as f64 - BL_STEER) / BL_STEER
            };
            let cws = cws.clamp(0.0, 1.25);
            let cn = NULL_C + W_SSEP * (1.0 - (vh / vmax) * (vh / vmax)) + W_SWSEP * cws;
            if cn < best_c && !pass {
                bux = 0.0;
                buy = 0.0;
                b_free = 0.0;
            }
        }
        let d_stop = cur * cur / (2.0 * ab);
        let go = (bux != 0.0 || buy != 0.0) && (pass || b_free - D_SEP > d_stop);
        let (tvx, tvy) = if go { (bux * vp, buy * vp) } else { (0.0, 0.0) };
        let (ex, ey) = (tvx - cvx, tvy - cvy);
        let el = hypot(ex, ey);
        let (mut nvx, mut nvy) = (tvx, tvy);
        if el > 1e-9 {
            let tl = hypot(tvx, tvy);
            let turn = cur > 1e-3 && tl > 1e-3 && (tvx * cvx + tvy * cvy) / (tl * cur) < 0.7071;
            let am = if tl < cur {
                ab
            } else if turn {
                ar
            } else {
                af
            };
            let dv = el.min(am * dt);
            nvx = cvx + ex / el * dv;
            nvy = cvy + ey / el * dv;
        }
        let nv = hypot(nvx, nvy);
        let mut ok = nv > 1e-4
            && self.mv(
                i,
                self.x[i] as f64 + nvx * dt,
                self.y[i] as f64 + nvy * dt,
                t,
            );
        if ok {
            self.vx[i] = nvx as f32;
            self.vy[i] = nvy as f32;
        } else if nv <= 1e-4 {
            self.vx[i] = nvx as f32;
            self.vy[i] = nvy as f32;
            ok = true;
        }
        if !ok && self.pin_t[i] as f64 > SQUEEZE_T {
            let st2 = (vmax * dt * 0.5).max(0.02);
            for a2 in SIDE_STEPS {
                let (ca, sa) = (a2.cos(), a2.sin());
                let ux = dx * ca - dy * sa;
                let uy = dx * sa + dy * ca;
                if self.mv(
                    i,
                    self.x[i] as f64 + ux * st2,
                    self.y[i] as f64 + uy * st2,
                    t,
                ) {
                    ok = true;
                    break;
                }
            }
        }
        if !ok {
            self.vx[i] = 0.0;
            self.vy[i] = 0.0;
        }
    }
    fn resolve_overlaps(&mut self, t: f64) {
        self.pushing = true;
        let n = self.n;
        for _ in 0..STEER_PASSES {
            let mut worst = 0.0f64;
            for i in 0..n {
                if self.st[i] != 1 || self.place[i] != 0 {
                    continue;
                }
                let bi = ((self.x[i] as f64 - self.g.x0) / self.hs).floor() as i64;
                let bj = ((self.y[i] as f64 - self.g.y0) / self.hs).floor() as i64;
                let fb = self.fl[i] as usize * self.hx * self.hy;
                for jj in bj - 1..=bj + 1 {
                    if jj < 0 || jj >= self.hy as i64 {
                        continue;
                    }
                    for ii in bi - 1..=bi + 1 {
                        if ii < 0 || ii >= self.hx as i64 {
                            continue;
                        }
                        let mut k = self.head[fb + jj as usize * self.hx + ii as usize];
                        while k >= 0 {
                            let ku = k as usize;
                            let nk = self.next[ku];
                            if ku <= i
                                || self.st[ku] != 1
                                || self.place[ku] != 0
                                || self.fl[ku] != self.fl[i]
                            {
                                k = nk;
                                continue;
                            }
                            let ex2 = self.x[ku] as f64 - self.x[i] as f64;
                            let ey2 = self.y[ku] as f64 - self.y[i] as f64;
                            let d2 = ex2 * ex2 + ey2 * ey2;
                            let rr = self.rad[i] as f64
                                * (if self.pin_t[i] as f64 > SQUEEZE_T {
                                    SQUEEZE
                                } else {
                                    1.0
                                })
                                + self.rad[ku] as f64
                                    * (if self.pin_t[ku] as f64 > SQUEEZE_T {
                                        SQUEEZE
                                    } else {
                                        1.0
                                    });
                            if d2 >= rr * rr {
                                k = nk;
                                continue;
                            }
                            let mut d = d2.sqrt();
                            let (mut nx2, mut ny2) = (ex2, ey2);
                            if d < 1e-4 {
                                let an = self.rnd.next() * 6.283;
                                nx2 = an.cos();
                                ny2 = an.sin();
                                d = 1.0;
                            }
                            let ov = rr - d2.sqrt();
                            if ov > worst {
                                worst = ov;
                            }
                            // people in a line hold their place; the one called forward is let through
                            let qm = |s: &Sim, a: usize| -> f64 {
                                if s.ext.queues.is_empty() {
                                    1.0
                                } else if s.q_svc[a] >= 0 {
                                    20.0
                                } else if s.q_in[a] != 0 {
                                    4.0
                                } else {
                                    1.0
                                }
                            };
                            let (pi2, pk2) = (
                                if self.ext.queues.is_empty() {
                                    self.prio[i] as f64
                                } else {
                                    self.prio[i] as f64 * qm(self, i)
                                },
                                if self.ext.queues.is_empty() {
                                    self.prio[ku] as f64
                                } else {
                                    self.prio[ku] as f64 * qm(self, ku)
                                },
                            );
                            let wi = pk2 / (pi2 + pk2);
                            let wk = 1.0 - wi;
                            let ok1 = self.mv(
                                i,
                                self.x[i] as f64 - nx2 / d * ov * wi,
                                self.y[i] as f64 - ny2 / d * ov * wi,
                                t,
                            );
                            let ok2 = self.mv(
                                ku,
                                self.x[ku] as f64 + nx2 / d * ov * wk,
                                self.y[ku] as f64 + ny2 / d * ov * wk,
                                t,
                            );
                            if !ok1 && ok2 {
                                self.mv(
                                    ku,
                                    self.x[ku] as f64 + nx2 / d * ov * wi,
                                    self.y[ku] as f64 + ny2 / d * ov * wi,
                                    t,
                                );
                            } else if ok1 && !ok2 {
                                self.mv(
                                    i,
                                    self.x[i] as f64 - nx2 / d * ov * wk,
                                    self.y[i] as f64 - ny2 / d * ov * wk,
                                    t,
                                );
                            }
                            k = nk;
                        }
                    }
                }
            }
            if worst < 0.01 {
                break;
            }
        }
        self.pushing = false;
    }
    fn next_portal(&mut self, r: FRef, g: usize) -> i32 {
        let key = r;
        let total = self.g.total;
        let cached = self
            .portal_cache
            .entry(key)
            .or_insert_with(|| vec![0; total])[g];
        if cached != 0 {
            return cached;
        }
        let gr = &self.g;
        let d = self.fld(r);
        let (n, nx, ny) = (gr.n, gr.nx, gr.ny);
        let mut k = g;
        let mut res = 1;
        for _ in 0..18 {
            if gr.exit_at[k] >= 0 {
                res = 2 + 2 * gr.exit_at[k] as i32;
                break;
            }
            if gr.door_at[k] >= 0 {
                res = 3 + 2 * gr.door_at[k] as i32;
                break;
            }
            if gr.port_at[k] != 0 || gr.elev_at[k] >= 0 {
                break;
            }
            let f = k / n;
            let cc = k - f * n;
            let ii = cc % nx;
            let jj = (cc - ii) / nx;
            let mut bk: i64 = -1;
            let mut bd = d[k];
            for &(di, dj) in &[
                (1i64, 0i64),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (i2, j2) = (ii as i64 + di, jj as i64 + dj);
                if i2 < 0 || j2 < 0 || i2 >= nx as i64 || j2 >= ny as i64 {
                    continue;
                }
                let k2 = f * n + j2 as usize * nx + i2 as usize;
                if gr.walk[k2] != 0 && d[k2] < bd {
                    bd = d[k2];
                    bk = k2 as i64;
                }
            }
            if bk < 0 {
                break;
            }
            k = bk as usize;
        }
        self.portal_cache.get_mut(&key).unwrap()[g] = res;
        res
    }
    fn portal_seek(&mut self, i: usize, idx: usize, is_exit: bool, r: FRef) {
        let o = if is_exit {
            self.g.exits[idx].clone()
        } else {
            self.g.doors[idx].clone()
        };
        let (ux, uy) = (o.b[0] - o.a[0], o.b[1] - o.a[1]);
        let mut l = hypot(ux, uy);
        if l == 0.0 {
            l = 1.0;
        }
        let (nx2, ny2) = (uy / l, -ux / l);
        let (mx, my) = ((o.a[0] + o.b[0]) / 2.0, (o.a[1] + o.b[1]) / 2.0);
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        let side = (xi - mx) * nx2 + (yi - my) * ny2;
        let down: f64;
        if is_exit {
            down = if side > 0.0 { -1.0 } else { 1.0 };
        } else {
            let f = self.fl[i] as usize;
            let ca = self.cell_of(f, mx + nx2 * 0.6, my + ny2 * 0.6);
            let cb = self.cell_of(f, mx - nx2 * 0.6, my - ny2 * 0.6);
            let d = self.fld(r);
            let da = if ca >= 0 && self.g.walk[ca as usize] != 0 {
                d[ca as usize]
            } else {
                INF
            };
            let db = if cb >= 0 && self.g.walk[cb as usize] != 0 {
                d[cb as usize]
            } else {
                INF
            };
            if da == db {
                return;
            }
            down = if da < db { 1.0 } else { -1.0 };
        }
        if side * down > -0.02 {
            return;
        }
        let ri = self.rad[i] as f64;
        let m =
            (ri * if self.pin_t[i] as f64 > SQUEEZE_T {
                MIN_SQUEEZE
            } else {
                1.0
            } + 0.02)
                .min(l / 2.0);
        let s_raw = ((xi - o.a[0]) * ux + (yi - o.a[1]) * uy) / l;
        let s2 = m.max((l - m).min(s_raw));
        let near = -side * down < ri + 0.3;
        let off = if (s_raw - s2).abs() > 0.02 {
            -down
                * (if near {
                    (ri + 0.05).max(-side * down)
                } else {
                    ri + 0.05
                })
        } else {
            down * (ri + 0.1)
        };
        let px = o.a[0] + ux / l * s2 + nx2 * off;
        let py = o.a[1] + uy / l * s2 + ny2 * off;
        let (tx, ty) = (px - xi, py - yi);
        let tl = hypot(tx, ty);
        if tl < 1e-6 {
            return;
        }
        let f = self.fl[i] as usize;
        let stp = self.g.cell * 0.5;
        let lim = ri * 0.9;
        let mut s3 = stp;
        while s3 < tl {
            let qx = xi + tx / tl * s3;
            let qy = yi + ty / tl * s3;
            if self.goal_at(f, qx, qy) {
                break;
            }
            if self.wd_at(f, qx, qy) < lim {
                return;
            }
            s3 += stp;
        }
        self.gx = tx / tl;
        self.gy = ty / tl;
    }
    fn clear_line(&self, f: usize, ax: f64, ay: f64, bx: f64, by: f64, r: f64) -> bool {
        let l = hypot(bx - ax, by - ay);
        let st2 = self.g.cell * 0.5;
        let mut s3 = st2;
        while s3 < l {
            let qx = ax + (bx - ax) * s3 / l;
            let qy = ay + (by - ay) * s3 / l;
            let w0 = self.wd_at(f, qx, qy);
            if w0 < r {
                return false;
            }
            s3 += st2.max(w0 - r);
        }
        true
    }
    fn look_ahead(&mut self, i: usize, r: FRef, g: usize) -> bool {
        let gr = &self.g;
        let d = self.fld(r);
        let (n, nx, ny) = (gr.n, gr.nx, gr.ny);
        let mut k = g;
        let mut cells: Vec<usize> = Vec::with_capacity(12);
        for _ in 0..12 {
            let f = k / n;
            let cc = k - f * n;
            let ii = cc % nx;
            let jj = (cc - ii) / nx;
            let mut bk: i64 = -1;
            let mut bd = d[k];
            for &(di, dj) in &[
                (1i64, 0i64),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (i2, j2) = (ii as i64 + di, jj as i64 + dj);
                if i2 < 0 || j2 < 0 || i2 >= nx as i64 || j2 >= ny as i64 {
                    continue;
                }
                let k2 = f * n + j2 as usize * nx + i2 as usize;
                if gr.walk[k2] != 0 && d[k2] < bd {
                    bd = d[k2];
                    bk = k2 as i64;
                }
            }
            if bk < 0 {
                break;
            }
            let bku = bk as usize;
            if gr.exit_at[bku] >= 0
                || gr.door_at[bku] >= 0
                || gr.port_at[bku] != 0
                || gr.elev_at[bku] >= 0
            {
                break;
            }
            k = bku;
            cells.push(k);
        }
        let f = self.fl[i] as usize;
        let r = self.rad[i] as f64
            * if self.pin_t[i] as f64 > SQUEEZE_T {
                MIN_SQUEEZE
            } else {
                1.0
            };
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        let mut q = cells.len() as i64 - 1;
        while q >= 1 {
            let c2 = cells[q as usize] - f * n;
            let ii = c2 % nx;
            let jj = (c2 - ii) / nx;
            let px = self.g.x0 + (ii as f64 + 0.5) * self.g.cell;
            let py = self.g.y0 + (jj as f64 + 0.5) * self.g.cell;
            if self.clear_line(f, xi, yi, px, py, r) {
                let (tx, ty) = (px - xi, py - yi);
                let tl = hypot(tx, ty);
                if tl < 1e-6 {
                    return false;
                }
                self.gx = tx / tl;
                self.gy = ty / tl;
                return true;
            }
            q -= 1;
        }
        false
    }
    fn mv(&mut self, i: usize, mut px: f64, mut py: f64, t: f64) -> bool {
        let (ox, oy) = (self.x[i] as f64, self.y[i] as f64);
        let f = self.fl[i] as usize;
        let c0 = self.cell_of(f, ox, oy);
        let mut c1 = self.cell_of(f, px, py);
        if c1 < 0 || self.g.walk[c1 as usize] == 0 {
            c1 = self.cell_of(f, px, oy);
            if c1 >= 0 && self.g.walk[c1 as usize] != 0 {
                py = oy;
            } else {
                c1 = self.cell_of(f, ox, py);
                if c1 >= 0 && self.g.walk[c1 as usize] != 0 {
                    px = ox;
                } else {
                    return false;
                }
            }
        }
        let di = if c0 >= 0 && self.g.door_at[c0 as usize] >= 0 {
            self.g.door_at[c0 as usize] as i64
        } else if c1 >= 0 {
            self.g.door_at[c1 as usize] as i64
        } else {
            -1
        };
        if di >= 0 {
            let du = di as usize;
            if crosses(ox, oy, px, py, &self.g.doors[du]) {
                let d = &self.g.doors[du];
                if d.closed {
                    return false;
                }
                if !d.acc_mask.is_empty()
                    && d.acc_mask.get(self.prof[i] as usize).copied().unwrap_or(1) == 0
                {
                    return false;
                }
                if d.oneway != 0 {
                    let dot = (px - ox) * d.px + (py - oy) * d.py;
                    if if d.oneway > 0 { dot < 0.0 } else { dot > 0.0 } {
                        return false;
                    }
                }
                if d.tokens < 1.0 {
                    return false;
                }
                if self.g.sfpe {
                    let into = if ((px - ox) * d.px + (py - oy) * d.py) > 0.0 {
                        d.room_a
                    } else {
                        d.room_b
                    };
                    if into >= 0 && self.room_d[into as usize] as f64 >= self.dmax {
                        return false;
                    }
                }
                let d = &mut self.g.doors[du];
                d.tokens -= 1.0;
                d.cross += 1;
                // a person shuffling back and forth through the same door is counted once
                if self.last_door[i] != du as i32 {
                    self.last_door[i] = du as i32;
                    d.count += 1;
                    d.last = t;
                    if d.first < 0.0 {
                        d.first = t;
                    }
                }
            }
        }
        let (fx, fy) = (f32r(px), f32r(py));
        let cf = self.cell_of(f, fx, fy);
        if cf < 0 || self.g.walk[cf as usize] == 0 {
            return false;
        }
        if !self.pushing {
            self.trav[i] = (self.trav[i] as f64 + hypot(px - ox, py - oy)) as f32;
        }
        self.x[i] = px as f32;
        self.y[i] = py as f32;
        true
    }

    fn travel_time(&self, k: usize, from: usize, to: usize) -> f64 {
        (self.g.floor_z[to] - self.g.floor_z[from]).abs() / self.g.lifts[k].speed + 2.0
    }
    fn step_lifts(&mut self, dt: f64) {
        for k in 0..self.g.lifts.len() {
            if self.g.lifts[k].served.is_empty() {
                continue;
            }
            self.g.lifts[k].timer -= dt;
            let state = self.g.lifts[k].state.clone();
            if state == LiftState::Idle {
                let (at, disch) = (self.g.lifts[k].at, self.g.lifts[k].discharge);
                if !self.g.lifts[k].riders.is_empty() {
                    let open = at == disch;
                    let tt = if open {
                        self.g.lifts[k].open_delay
                    } else {
                        self.travel_time(k, at, disch)
                    };
                    let el = &mut self.g.lifts[k];
                    el.target = disch as i64;
                    el.state = if open {
                        LiftState::Open
                    } else {
                        LiftState::Move
                    };
                    el.timer = tt;
                    continue;
                }
                let mut pick: i64 = -1;
                for q in (0..self.g.lifts[k].served.len()).rev() {
                    if !self.g.lifts[k].queue[q].is_empty() {
                        pick = self.g.lifts[k].served[q] as i64;
                        break;
                    }
                }
                if pick >= 0 {
                    let open = at as i64 == pick;
                    let tt = if open {
                        self.g.lifts[k].open_delay
                    } else {
                        self.travel_time(k, at, pick as usize)
                    };
                    let el = &mut self.g.lifts[k];
                    el.target = pick;
                    el.state = if open {
                        LiftState::Open
                    } else {
                        LiftState::Move
                    };
                    el.timer = tt;
                }
                continue;
            }
            if self.g.lifts[k].timer > 0.0 {
                continue;
            }
            match state {
                LiftState::Move => {
                    let el = &mut self.g.lifts[k];
                    el.at = el.target as usize;
                    el.state = LiftState::Open;
                    el.timer = el.open_delay;
                    el.trips += 1;
                }
                LiftState::Open => {
                    let (at, disch) = (self.g.lifts[k].at, self.g.lifts[k].discharge);
                    let here = self.g.lifts[k].served.iter().position(|&q| q == at);
                    if at == disch && !self.g.lifts[k].riders.is_empty() {
                        let cells = here
                            .map(|h| self.g.elev_cells[k][h].clone())
                            .unwrap_or_default();
                        let riders = std::mem::take(&mut self.g.lifts[k].riders);
                        for i in riders {
                            let mut g: i64 = if cells.is_empty() {
                                -1
                            } else {
                                cells[(self.rnd.next() * cells.len() as f64) as usize] as i64
                            };
                            if g < 0 || self.g.walk[g as usize] == 0 {
                                g = cells
                                    .iter()
                                    .find(|&&q| self.g.walk[q] != 0)
                                    .map(|&q| q as i64)
                                    .unwrap_or(-1);
                            }
                            if g < 0 {
                                let t = self.t;
                                self.retire(i, t, -1);
                                continue;
                            }
                            let gu = g as usize;
                            let f = gu / self.g.n;
                            let c = gu - f * self.g.n;
                            let ii = c % self.g.nx;
                            let jj = (c - ii) / self.g.nx;
                            let r1 = self.rnd.next();
                            self.x[i] = (self.g.x0
                                + (ii as f64 + 0.5) * self.g.cell
                                + (r1 - 0.5) * self.g.cell * 0.5)
                                as f32;
                            let r2 = self.rnd.next();
                            self.y[i] = (self.g.y0
                                + (jj as f64 + 0.5) * self.g.cell
                                + (r2 - 0.5) * self.g.cell * 0.5)
                                as f32;
                            self.fl[i] = f as i8;
                            self.place[i] = 0;
                            self.elev_of[i] = -1;
                            self.lift_done[i] = 1;
                            self.vx[i] = 0.0;
                            self.vy[i] = 0.0;
                            self.g.lifts[k].count += 1;
                        }
                    }
                    if let Some(h) = here {
                        if at != disch {
                            while self.g.lifts[k].riders.len() < self.g.lifts[k].capacity {
                                let Some(i) = self.g.lifts[k].queue[h].pop_front() else {
                                    break;
                                };
                                if self.st[i] == 2 {
                                    continue;
                                }
                                self.place[i] = 3;
                                self.g.lifts[k].riders.push(i);
                            }
                            let el = &mut self.g.lifts[k];
                            if el.riders.len() > el.peak {
                                el.peak = el.riders.len();
                            }
                        }
                    }
                    let el = &mut self.g.lifts[k];
                    el.state = LiftState::Close;
                    el.timer = el.close_delay;
                }
                LiftState::Close => {
                    let el = &mut self.g.lifts[k];
                    el.state = LiftState::Idle;
                    el.timer = 0.0;
                }
                LiftState::Idle => {}
            }
        }
    }

    pub fn summary(&self) -> Summary {
        let n = self.n;
        let (
            mut sum,
            mut max_t,
            mut max_trav,
            mut sum_trav,
            mut c,
            mut max_climb,
            mut sum_q,
            mut max_q,
        ) = (0.0, 0.0f64, 0.0f64, 0.0, 0usize, 0.0f64, 0.0, 0.0f64);
        for i in 0..n {
            sum_q += self.q_t[i] as f64;
            if self.q_t[i] as f64 > max_q {
                max_q = self.q_t[i] as f64;
            }
        }
        for i in 0..n {
            if self.st[i] == 2 {
                let o = self.out_t[i] as f64;
                sum += o;
                c += 1;
                if o > max_t {
                    max_t = o;
                }
                sum_trav += self.trav[i] as f64;
                if self.trav[i] as f64 > max_trav {
                    max_trav = self.trav[i] as f64;
                }
                if self.climb[i] as f64 > max_climb {
                    max_climb = self.climb[i] as f64;
                }
            }
        }
        let mut res = Summary {
            total: n,
            out: c,
            time: max_t,
            avg_time: if c > 0 { sum / c as f64 } else { 0.0 },
            max_travel: max_trav,
            avg_travel: if c > 0 { sum_trav / c as f64 } else { 0.0 },
            max_climb,
            avg_queue: if n > 0 { sum_q / n as f64 } else { 0.0 },
            max_queue: max_q,
            parked: 0,
            parked_time: 0.0,
            assisted: 0,
            stuck: self.stuck,
            fed_max: None,
            fed03: 0,
            fed1: 0,
        };
        if self.has_ext {
            let (mut pk, mut pkt, mut asn, mut fm, mut f03, mut f1) = (0, 0.0f64, 0, 0.0f64, 0, 0);
            for i in 0..n {
                if self.parked[i] != 0 {
                    pk += 1;
                    if self.arr_t[i] as f64 > pkt {
                        pkt = self.arr_t[i] as f64;
                    }
                }
                if self.assisted[i] != 0 {
                    asn += 1;
                }
                let f = self.fed[i] as f64;
                if f > fm {
                    fm = f;
                }
                if f >= 0.3 {
                    f03 += 1;
                }
                if f >= 1.0 {
                    f1 += 1;
                }
            }
            res.parked = pk;
            res.parked_time = pkt;
            res.assisted = asn;
            res.time = max_t.max(pkt);
            if self.smoke.is_some() {
                res.fed_max = Some(fm);
                res.fed03 = f03;
                res.fed1 = f1;
            }
        }
        res
    }
}

// ------------------------------------------------ optional features: goals, help, smoke --
impl Sim {
    fn push_dyn(&mut self, d: Vec<f32>) -> usize {
        self.dyn_fields.push(d);
        self.dyn_fields.len() - 1
    }
    /// Field to the part of a room at least 1.5 m from its openings and 0.5 m from its walls (engine.js roomField).
    fn room_field(&mut self, c: usize, ri: usize, g3: usize) -> FRef {
        if let Some(&k) = self.room_fields.get(&(c + 4 * g3, ri)) {
            return FRef::Dyn(k);
        }
        let g = &self.g;
        let (n, nx, ny, x0, y0, cell) = (g.n, g.nx, g.ny, g.x0, g.y0, g.cell);
        let all: Vec<usize> = (0..g.total)
            .filter(|&q| g.room_at[q] == ri as i16 && g.walk[q] != 0)
            .collect();
        let mut open2: Vec<(f64, f64)> = vec![];
        if !all.is_empty() {
            let f = all[0] / n;
            for q in f * n..(f + 1) * n {
                if !(g.door_at[q] >= 0
                    || g.exit_at[q] >= 0
                    || g.port_at[q] != 0
                    || g.elev_at[q] >= 0)
                {
                    continue;
                }
                let c0 = q - f * n;
                let (i, j) = ((c0 % nx) as i64, (c0 / nx) as i64);
                let mut near = false;
                'nb: for dj in -3i64..=3 {
                    for di in -3i64..=3 {
                        let (ii, jj) = (i + di, j + dj);
                        if ii < 0 || jj < 0 || ii >= nx as i64 || jj >= ny as i64 {
                            continue;
                        }
                        if g.room_at[f * n + jj as usize * nx + ii as usize] == ri as i16 {
                            near = true;
                            break 'nb;
                        }
                    }
                }
                if near {
                    open2.push((x0 + (i as f64 + 0.5) * cell, y0 + (j as f64 + 0.5) * cell));
                }
            }
        }
        let mut seeds: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&q| {
                if (g.wd[q] as f64) < 0.5 {
                    return false;
                }
                let f = q / n;
                let c0 = q - f * n;
                let (i, j) = (c0 % nx, c0 / nx);
                let (px, py) = (x0 + (i as f64 + 0.5) * cell, y0 + (j as f64 + 0.5) * cell);
                !open2
                    .iter()
                    .any(|o| (o.0 - px) * (o.0 - px) + (o.1 - py) * (o.1 - py) < 2.25)
            })
            .collect();
        if seeds.is_empty() {
            seeds = all;
        }
        let b = self.block_of(g3);
        let d = self.g.field_b(&seeds, c, b.as_deref());
        let k = self.push_dyn(d);
        self.room_fields.insert((c + 4 * g3, ri), k);
        FRef::Dyn(k)
    }
    fn step_ix(&self, i: usize) -> Option<(usize, usize)> {
        let b = self.bh[i];
        if b < 0 {
            return None;
        }
        let b = b as usize;
        let k = self.bs[i] as usize;
        if k < self.ext.behaviours[b].steps.len() {
            Some((b, k))
        } else {
            None
        }
    }
    fn exit_ok(&self, i: usize, e: usize) -> bool {
        if self.ex_closed.get(e).copied().unwrap_or(0) != 0 {
            return false;
        }
        if self.role[i] == 2 && self.carry[i] >= 0 {
            return true;
        }
        match self.step_ix(i) {
            Some((b, k)) => {
                let sx = &self.ext.behaviours[b].steps[k];
                !(sx.t == StepKind::Exits
                    && !sx.mask.is_empty()
                    && sx.mask.get(e).copied().unwrap_or(0) == 0)
            }
            None => true,
        }
    }
    fn pick_exit(&mut self, i: usize, g: usize) {
        let (mut be, mut bd) = (-1i32, INF);
        for e in 0..self.g.exits.len() {
            if !self.exit_ok(i, e) {
                continue;
            }
            let d = self.g.fields[self.fc(i)][e][g];
            if d < bd {
                bd = d;
                be = e as i32;
            }
        }
        if be >= 0 {
            self.target[i] = be as i16;
        }
    }
    fn park(&mut self, i: usize, t: f64) {
        self.parked[i] = 1;
        self.arr_t[i] = t as f32;
        self.parked_n += 1;
        self.last_park = t;
        self.vx[i] = 0.0;
        self.vy[i] = 0.0;
        self.sp[i] = 0.0;
    }
    fn attach(&mut self, h: usize, c: usize) {
        self.carry[h] = c as i32;
        self.carried_by[c] = h as i32;
        self.place[c] = 4;
        self.st[c] = 1;
        self.assisted[c] = 1;
        self.v0own[h] = self.v0[h];
        self.rad_own[h] = self.rad[h];
        self.cls_own[h] = self.cls[h];
        let asp = self
            .profs
            .get(self.prof[c] as usize)
            .map(|p| p.assist_speed)
            .unwrap_or(0.0);
        self.v0[h] = (if asp > 0.0 { asp } else { self.v0[c] as f64 }).max(0.05) as f32;
        self.rad[h] = self.rad[h].max(self.rad[c]);
        self.cls[h] = self.cls[c];
        self.claim[h] = -1;
    }
    fn detach(&mut self, h: usize) {
        let c = self.carry[h];
        if c < 0 {
            return;
        }
        self.carry[h] = -1;
        self.carried_by[c as usize] = -1;
        self.v0[h] = self.v0own[h];
        self.rad[h] = self.rad_own[h];
        self.cls[h] = self.cls_own[h];
    }
    fn open_client(&self, h: usize) -> bool {
        let nr = self.no_reach.get(&h);
        self.clients.iter().any(|&c| {
            self.st[c] == 0
                && self.carried_by[c] < 0
                && self.claimed_by[c] < 0
                && !nr.is_some_and(|s| s.contains(&c))
        })
    }
    /// 0 head for an exit, 1 follow rf[i], -1 stand still this step, -2 has left (engine.js goalStep).
    fn goal_step(&mut self, i: usize, g: usize, t: f64) -> i32 {
        if self.role[i] == 2 {
            let c = self.carry[i];
            if c >= 0 {
                let c = c as usize;
                if self.assist_to < 0 {
                    self.non_exit[i] = 0;
                    return 0;
                }
                let r = self.room_field(
                    self.cls[i] as usize,
                    self.assist_to as usize,
                    self.grp_of(i),
                );
                let dg = self.fld(r)[g];
                if dg == INF {
                    self.non_exit[i] = 0;
                    return 0;
                }
                if dg == 0.0 {
                    self.place[c] = 0;
                    self.x[c] = (self.x[i] as f64 + 0.3 * (self.rnd.next() - 0.5)) as f32;
                    self.y[c] = (self.y[i] as f64 + 0.3 * (self.rnd.next() - 0.5)) as f32;
                    self.fl[c] = self.fl[i];
                    self.park(c, t);
                    self.detach(i);
                    return -1;
                }
                self.rf[i] = Some(r);
                self.non_exit[i] = 1;
                return 1;
            }
            if self.claim[i] < 0 && self.open_client(i) {
                let (mut best, mut bd) = (-1i64, f64::INFINITY);
                for &c2 in &self.clients {
                    if self.st[c2] != 0
                        || self.carried_by[c2] >= 0
                        || self.claimed_by[c2] >= 0
                        || self.no_reach.get(&i).is_some_and(|s| s.contains(&c2))
                    {
                        continue;
                    }
                    let d = hypot(
                        self.x[c2] as f64 - self.x[i] as f64,
                        self.y[c2] as f64 - self.y[i] as f64,
                    ) + 1000.0 * (self.fl[c2] as f64 - self.fl[i] as f64).abs();
                    if d < bd {
                        bd = d;
                        best = c2 as i64;
                    }
                }
                if best >= 0 {
                    let b = best as usize;
                    let cc = self.cell_of(self.fl[b] as usize, self.x[b] as f64, self.y[b] as f64);
                    let mut ok = false;
                    if cc >= 0 {
                        let bb = self.block_of(self.grp_of(i));
                        let d = self
                            .g
                            .field_b(&[cc as usize], self.cls[i] as usize, bb.as_deref());
                        if d[g] != INF {
                            // a field used once: free the one this helper followed before
                            if let Some(FRef::Dyn(old)) = self.rf[i] {
                                if !self.room_fields.values().any(|&v| v == old)
                                    && !self.point_fields.values().any(|&v| v == old)
                                {
                                    self.dyn_fields[old] = vec![];
                                    self.portal_cache.remove(&FRef::Dyn(old));
                                }
                            }
                            let k = self.push_dyn(d);
                            self.claim[i] = b as i32;
                            self.claimed_by[b] = i as i32;
                            self.rf[i] = Some(FRef::Dyn(k));
                            ok = true;
                        }
                    }
                    if !ok {
                        self.no_reach.entry(i).or_default().insert(b);
                    }
                }
            }
            if self.claim[i] >= 0 {
                let c2 = self.claim[i] as usize;
                if self.fl[c2] == self.fl[i]
                    && hypot(
                        self.x[c2] as f64 - self.x[i] as f64,
                        self.y[c2] as f64 - self.y[i] as f64,
                    ) < self.rad[i] as f64 + self.rad[c2] as f64 + 0.4
                {
                    self.attach(i, c2);
                    self.pick_exit(i, g);
                    self.non_exit[i] = if self.assist_to >= 0 { 1 } else { 0 };
                    return -1;
                }
                self.non_exit[i] = 1;
                return 1;
            }
            if self.open_client(i) {
                self.vx[i] = 0.0;
                self.vy[i] = 0.0;
                self.sp[i] = 0.0;
                return -1;
            }
        }
        for _ in 0..12 {
            let Some((b, k)) = self.step_ix(i) else {
                if self.non_exit[i] != 0 {
                    self.non_exit[i] = 0;
                    self.pick_exit(i, g);
                }
                return 0;
            };
            let (kind, secs, room) = {
                let sx = &self.ext.behaviours[b].steps[k];
                (sx.t, sx.s, sx.room)
            };
            match kind {
                StepKind::Exit | StepKind::Exits => {
                    if self.non_exit[i] != 0 {
                        self.non_exit[i] = 0;
                        self.pick_exit(i, g);
                    }
                    return 0;
                }
                StepKind::Room => {
                    if room < 0 || room as usize >= self.g.rooms.len() {
                        self.bs[i] += 1;
                        self.goal_t[i] = -1.0;
                        continue;
                    }
                    let r = self.room_field(self.cls[i] as usize, room as usize, self.grp_of(i));
                    let dg = self.fld(r)[g];
                    if dg == INF || dg == 0.0 {
                        self.bs[i] += 1;
                        self.goal_t[i] = -1.0;
                        continue;
                    }
                    self.rf[i] = Some(r);
                    self.non_exit[i] = 1;
                    return 1;
                }
                StepKind::Wait => {
                    if self.goal_t[i] < 0.0 {
                        self.goal_t[i] = (t + secs.max(0.0)) as f32;
                    }
                    if t < self.goal_t[i] as f64 {
                        self.non_exit[i] = 1;
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                        return -1;
                    }
                    self.bs[i] += 1;
                    self.goal_t[i] = -1.0;
                    continue;
                }
                StepKind::Stay => {
                    self.non_exit[i] = 1;
                    self.park(i, t);
                    return -1;
                }
                StepKind::Remove => {
                    self.retire(i, t, -1);
                    return -2;
                }
                StepKind::Point => {
                    let (f, px, py, r) = {
                        let sx = &self.ext.behaviours[b].steps[k];
                        (sx.floor, sx.x, sx.y, if sx.r > 0.0 { sx.r } else { 0.5 })
                    };
                    if self.near_pt(i, f, px, py, r) {
                        self.next_step(i);
                        continue;
                    }
                    let kk = self.seek_point(i, g, f, px, py);
                    if kk == -3 {
                        self.next_step(i);
                        continue;
                    }
                    self.non_exit[i] = 1;
                    return kk;
                }
                StepKind::Until => {
                    if t < secs {
                        self.non_exit[i] = 1;
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                        return -1;
                    }
                    self.next_step(i);
                    continue;
                }
                StepKind::Beh => {
                    let to = self.ext.behaviours[b].steps[k].to;
                    if to >= 0
                        && (to as usize) < self.ext.behaviours.len()
                        && to != self.bh[i] as i32
                    {
                        self.bh[i] = to as i16;
                        self.bs[i] = 0;
                    } else {
                        self.bs[i] += 1;
                    }
                    self.goal_t[i] = -1.0;
                    continue;
                }
                StepKind::Profile => {
                    let to = self.ext.behaviours[b].steps[k].to;
                    if to >= 0 && (to as usize) < self.profs.len() && to != self.prof[i] as i32 {
                        // the person keeps their place in the speed range
                        let p1 = self
                            .profs
                            .get(self.prof[i] as usize)
                            .unwrap_or(&self.profs[0])
                            .clone();
                        let p2 = self.profs[to as usize].clone();
                        let pspeed = pos(&self.g.params, "speed", 1.19);
                        let s1 = if p1.speed > 0.0 { p1.speed } else { pspeed };
                        let s2 = if p2.speed > 0.0 { p2.speed } else { pspeed };
                        if self.carry[i] < 0 {
                            self.v0[i] = (self.v0[i] as f64 * s2 / s1).max(0.05) as f32;
                            self.rad[i] = ((if p2.diameter > 0.0 {
                                p2.diameter
                            } else {
                                2.0 * BODY
                            }) / 2.0)
                                .max(0.1) as f32;
                            self.cls[i] = if p2.no_stairs && self.g.classes > 1 {
                                1
                            } else {
                                0
                            };
                        }
                        self.prof[i] = to as i16;
                        if !self.acc.is_empty() {
                            self.acc[i] = self.acc_p.get(to as usize).copied().unwrap_or(0);
                        }
                        self.prio[i] =
                            (if p2.priority > 0.0 { p2.priority } else { 1.0 }).max(0.1) as f32;
                    }
                    self.next_step(i);
                    continue;
                }
                StepKind::Speed => {
                    let (v, mul) = {
                        let sx = &self.ext.behaviours[b].steps[k];
                        (sx.v, sx.mul)
                    };
                    if self.carry[i] < 0 {
                        if v > 0.0 {
                            self.v0[i] = v.max(0.05) as f32;
                        } else if mul > 0.0 {
                            self.v0[i] = (self.v0[i] as f64 * mul).max(0.05) as f32;
                        }
                    }
                    self.next_step(i);
                    continue;
                }
                StepKind::Resume => {
                    if let Some(q) = self.saved[i].pop() {
                        self.bh[i] = q.0;
                        self.bs[i] = q.1;
                        self.goal_t[i] = q.2;
                        self.cur_rank[i] = q.3;
                        self.non_exit[i] = 1;
                        if self.bh[i] < 0 {
                            self.non_exit[i] = 0;
                            self.pick_exit(i, g);
                            return 0;
                        }
                    } else {
                        self.next_step(i);
                    }
                    continue;
                }
                StepKind::Queue => {
                    let mut qi = self.q_of[i];
                    if qi < 0 {
                        let (mut bq, mut bl) = (-1i32, f64::INFINITY);
                        let list = self.ext.behaviours[b].steps[k].queues.clone();
                        for c in list {
                            if c >= self.queues.len() || self.ext.queues[c].services.is_empty() {
                                continue;
                            }
                            let q = &self.queues[c];
                            let load = (q.line.len() + q.svc.iter().filter(|s3| s3.0 >= 0).count())
                                as f64
                                / self.ext.queues[c].services.len() as f64;
                            if load < bl {
                                bl = load;
                                bq = c as i32;
                            }
                        }
                        if bq < 0 {
                            self.next_step(i);
                            continue;
                        }
                        qi = bq;
                        self.q_of[i] = bq;
                        self.q_in[i] = 0;
                        self.q_near[i] = 0.0;
                    }
                    let qu = qi as usize;
                    let qfloor = self.ext.queues[qu].floor;
                    self.non_exit[i] = 1;
                    if self.q_in[i] == 0 {
                        // walk to the back of the line; join it, in order of arrival, once next to its end
                        let sl = self.slot_at(qu, self.queues[qu].line.len());
                        if self.near_pt(i, qfloor, sl.0, sl.1, 1.5) {
                            self.q_in[i] = 1;
                            self.queues[qu].line.push(i);
                            self.q_join[i] = t as f32;
                            let l = self.queues[qu].line.len();
                            if l > self.queues[qu].peak {
                                self.queues[qu].peak = l;
                            }
                        } else {
                            let kk = self.seek_point(i, g, qfloor, sl.0, sl.1);
                            if kk == -3 {
                                self.queues[qu].lost += 1;
                                self.leave_queue(i);
                                self.next_step(i);
                                continue;
                            }
                            return kk;
                        }
                    }
                    if self.q_svc[i] < 0 && self.queues[qu].line.first() == Some(&i) {
                        if let Some(kf) = self.queues[qu].svc.iter().position(|s3| s3.0 < 0) {
                            self.queues[qu].line.remove(0);
                            self.q_svc[i] = kf as i32;
                            self.queues[qu].svc[kf] = (i as i64, -1.0);
                            let w = t - self.q_join[i] as f64;
                            self.queues[qu].wait_sum += w;
                            if w > self.queues[qu].wait_max {
                                self.queues[qu].wait_max = w;
                            }
                        }
                    }
                    let (px, py);
                    if self.q_svc[i] >= 0 {
                        let ks = self.q_svc[i] as usize;
                        let sv = self.ext.queues[qu].services[ks];
                        let mut until = self.queues[qu].svc[ks].1;
                        // at the service point, or as near as the crowd lets them get for three seconds
                        if until < 0.0
                            && self.near_pt(i, qfloor, sv.0, sv.1, 1.2)
                            && (self.sp[i] as f64) < 0.15
                        {
                            self.q_near[i] = (self.q_near[i] as f64 + self.cur_dt) as f32;
                        } else if until < 0.0 {
                            self.q_near[i] = 0.0;
                        }
                        if until < 0.0
                            && (self.near_pt(i, qfloor, sv.0, sv.1, 0.4) || self.q_near[i] > 3.0)
                        {
                            until = t + sv.2.max(0.0);
                            self.queues[qu].svc[ks].1 = until;
                        }
                        if until >= 0.0 {
                            if t < until {
                                self.vx[i] = 0.0;
                                self.vy[i] = 0.0;
                                self.sp[i] = 0.0;
                                return -1;
                            }
                            self.queues[qu].svc[ks] = (-1, -1.0);
                            self.q_svc[i] = -1;
                            self.q_of[i] = -1;
                            self.q_in[i] = 0;
                            self.queues[qu].served += 1;
                            self.last_serve = t;
                            self.next_step(i);
                            continue;
                        }
                        px = sv.0;
                        py = sv.1;
                    } else {
                        let ix = self.queues[qu].line.iter().position(|&q| q == i);
                        // JS: slotAt(q, indexOf) with -1 when not in the line
                        let sl = match ix {
                            Some(ix) => self.slot_at(qu, ix),
                            None => self.slot_at_f(qu, -1.0),
                        };
                        px = sl.0;
                        py = sl.1;
                    }
                    if self.near_pt(i, qfloor, px, py, 0.12) {
                        self.vx[i] = 0.0;
                        self.vy[i] = 0.0;
                        self.sp[i] = 0.0;
                        return -1;
                    }
                    let kk = self.seek_point(i, g, qfloor, px, py);
                    if kk == -3 {
                        self.queues[qu].lost += 1;
                        self.leave_queue(i);
                        self.next_step(i);
                        continue;
                    }
                    return kk;
                }
                StepKind::Seat => {
                    let mut s3 = self.seat_of[i];
                    if s3 < 0 {
                        let set = self.ext.behaviours[b].steps[k].set.clone();
                        let (mut bd, mut bp) = (f64::INFINITY, f64::NEG_INFINITY);
                        for (kt, tg) in self.ext.targets.iter().enumerate() {
                            if self.seat_by[kt] >= 0 || (!set.is_empty() && tg.set != set) {
                                continue;
                            }
                            let d = hypot(tg.x - self.x[i] as f64, tg.y - self.y[i] as f64)
                                + 1000.0 * (tg.floor as f64 - self.fl[i] as f64).abs();
                            if tg.prio > bp || (tg.prio == bp && d < bd) {
                                bd = d;
                                bp = tg.prio;
                                s3 = kt as i32;
                            }
                        }
                        if s3 < 0 {
                            self.no_seat += 1;
                            self.next_step(i);
                            continue;
                        }
                        self.seat_of[i] = s3;
                        self.seat_by[s3 as usize] = i as i32;
                    }
                    let (tf, tx, ty) = {
                        let tg = &self.ext.targets[s3 as usize];
                        (tg.floor, tg.x, tg.y)
                    };
                    if self.near_pt(i, tf, tx, ty, 0.25) {
                        self.next_step(i);
                        continue;
                    }
                    let kk = self.seek_point(i, g, tf, tx, ty);
                    if kk == -3 {
                        self.seat_by[s3 as usize] = -1;
                        self.seat_of[i] = -1;
                        self.no_seat += 1;
                        self.next_step(i);
                        continue;
                    }
                    self.non_exit[i] = 1;
                    return kk;
                }
                StepKind::Unseat => {
                    if self.seat_of[i] >= 0 {
                        self.seat_by[self.seat_of[i] as usize] = -1;
                        self.seat_of[i] = -1;
                    }
                    self.next_step(i);
                    continue;
                }
                StepKind::Skip => {
                    self.bs[i] += 1;
                }
            }
        }
        0
    }
    /// Index into the exit fields for this person: their class, and their access group when doors are restricted.
    fn fc(&self, i: usize) -> usize {
        let c = self.cls[i] as usize;
        if self.acc.is_empty() {
            c
        } else {
            c + self.g.classes * self.acc[i] as usize
        }
    }
    fn grp_of(&self, i: usize) -> usize {
        if self.acc.is_empty() {
            0
        } else {
            self.acc[i] as usize
        }
    }
    /// The closed doors together with the doors shut to an access group.
    fn block_of(&mut self, g2: usize) -> Option<Vec<u8>> {
        if g2 == 0 {
            return self.block.clone();
        }
        if self.acc_u[g2].is_none() {
            let mut b = self.acc_b[g2].clone();
            if let Some(bl) = &self.block {
                for q in 0..b.len() {
                    if bl[q] != 0 {
                        b[q] = 1;
                    }
                }
            }
            self.acc_u[g2] = Some(b);
        }
        self.acc_u[g2].clone()
    }
    /// Exit fields for each access group, stored after the ordinary ones: index class + classes x group.
    fn build_acc_fields(&mut self) {
        let (total, ne, nc) = (self.g.total, self.g.exits.len(), self.g.classes);
        let seeds: Vec<Vec<usize>> = (0..ne)
            .map(|ei| {
                (0..total)
                    .filter(|&g| self.g.exit_at[g] == ei as i16)
                    .collect()
            })
            .collect();
        self.g.fields.truncate(nc);
        for g2 in 1..self.acc_b.len() {
            self.acc_u[g2] = None;
            let b = self.block_of(g2);
            for c in 0..nc {
                let fs: Vec<Vec<f32>> = seeds
                    .iter()
                    .map(|sd| self.g.field_b(sd, c, b.as_deref()))
                    .collect();
                self.g.fields.push(fs);
            }
        }
    }
    /// Lift fields that respect shut doors and doors shut to an access group; index class + classes x group.
    fn build_lift_fields(&mut self) {
        if self.g.lifts.is_empty() {
            return;
        }
        let nc = self.g.classes;
        let groups = self.acc_b.len().max(1);
        let mut out: Vec<Vec<ElevField>> = vec![];
        for g2 in 0..groups {
            let b = if g2 == 0 {
                self.block.clone()
            } else {
                self.block_of(g2)
            };
            for c in 0..nc {
                let mut v = vec![];
                for ei in 0..self.g.lifts.len() {
                    let per: Vec<Option<Vec<f32>>> = self.g.elev_cells[ei]
                        .iter()
                        .map(|cells| {
                            if cells.is_empty() {
                                None
                            } else {
                                Some(self.g.field_b(cells, c, b.as_deref()))
                            }
                        })
                        .collect();
                    let mut exit_after = f64::INFINITY;
                    let e = &self.g.lifts[ei];
                    if let Some(k) = e.served.iter().position(|&q| q == e.discharge) {
                        for &q in &self.g.elev_cells[ei][k] {
                            for d in &self.g.fields[c + nc * g2] {
                                if (d[q] as f64) < exit_after {
                                    exit_after = d[q] as f64;
                                }
                            }
                        }
                    }
                    v.push(ElevField { per, exit_after });
                }
                out.push(v);
            }
        }
        self.g.elev_fields = out;
    }
    fn next_step(&mut self, i: usize) {
        self.bs[i] += 1;
        self.goal_t[i] = -1.0;
    }
    fn near_pt(&self, i: usize, f: usize, px: f64, py: f64, r: f64) -> bool {
        let (dx, dy) = (px - self.x[i] as f64, py - self.y[i] as f64);
        self.fl[i] as usize == f && dx * dx + dy * dy < r * r
    }
    fn point_field(&mut self, c: usize, cell_ix: usize, g3: usize) -> FRef {
        if let Some(&k) = self.point_fields.get(&(cell_ix, c + 4 * g3)) {
            return FRef::Dyn(k);
        }
        let b = self.block_of(g3);
        let d = self.g.field_b(&[cell_ix], c, b.as_deref());
        let k = self.push_dyn(d);
        self.point_fields.insert((cell_ix, c + 4 * g3), k);
        FRef::Dyn(k)
    }
    /// Head for a point: 2 = walk straight to it, 1 = follow rf[i] towards it, -3 = cannot get there.
    fn seek_point(&mut self, i: usize, g: usize, f: usize, px: f64, py: f64) -> i32 {
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        if self.fl[i] as usize == f {
            let d = hypot(px - xi, py - yi);
            if d < SEE_R
                && (d < 0.3 || self.clear_line(f, xi, yi, px, py, self.rad[i] as f64 * 0.9))
            {
                self.tg_x[i] = px as f32;
                self.tg_y[i] = py as f32;
                return 2;
            }
        }
        let c = self.cell_of(f, px, py);
        if c < 0 || self.g.walk[c as usize] == 0 {
            return -3;
        }
        let r = self.point_field(self.cls[i] as usize, c as usize, self.grp_of(i));
        let dg = self.fld(r)[g];
        if dg == INF {
            return -3;
        }
        if dg == 0.0 {
            self.tg_x[i] = px as f32;
            self.tg_y[i] = py as f32;
            return 2;
        }
        self.rf[i] = Some(r);
        1
    }
    fn slot_at(&self, qu: usize, k: usize) -> (f64, f64) {
        self.slot_at_f(qu, k as f64)
    }
    /// A point on a queue's line, k places back from its front (engine.js slotAt).
    fn slot_at_f(&self, qu: usize, k: f64) -> (f64, f64) {
        let q = &self.ext.queues[qu];
        let p = &q.path;
        let mut left = k * q.spacing;
        if p.is_empty() {
            return match q.services.first() {
                Some(sv) => (sv.0, sv.1),
                None => (0.0, 0.0),
            };
        }
        let mut a = 0;
        while a + 1 < p.len() {
            let l = hypot(p[a + 1][0] - p[a][0], p[a + 1][1] - p[a][1]);
            if left <= l || a + 2 == p.len() {
                let mut u = if l > 0.0 { left / l } else { 0.0 };
                while u > 1.0 {
                    let c = self.cell_of(
                        q.floor,
                        p[a][0] + (p[a + 1][0] - p[a][0]) * u,
                        p[a][1] + (p[a + 1][1] - p[a][1]) * u,
                    );
                    if c >= 0 && self.g.walk[c as usize] != 0 && self.g.wd[c as usize] as f64 > 0.25
                    {
                        break;
                    }
                    u -= q.spacing / l.max(1e-6);
                }
                if u < 0.0 {
                    u = 0.0;
                }
                return (
                    p[a][0] + (p[a + 1][0] - p[a][0]) * u,
                    p[a][1] + (p[a + 1][1] - p[a][1]) * u,
                );
            }
            left -= l;
            a += 1;
        }
        (p[0][0], p[0][1])
    }
    fn leave_queue(&mut self, i: usize) {
        let qi = self.q_of[i];
        if qi < 0 {
            return;
        }
        let q = &mut self.queues[qi as usize];
        if let Some(k) = q.line.iter().position(|&v| v == i) {
            q.line.remove(k);
        }
        if self.q_svc[i] >= 0 {
            q.svc[self.q_svc[i] as usize] = (-1, -1.0);
        }
        self.q_of[i] = -1;
        self.q_svc[i] = -1;
        self.q_in[i] = 0;
    }
    /// Doors and exits on a timetable (engine.js applyDoorStates).
    fn apply_door_states(&mut self, t: f64) {
        let mut ch = false;
        let n = self.n;
        for di in 0..self.ext.door_states.len() {
            loop {
                let (exit, ix, st3) = {
                    let d = &self.ext.door_states[di];
                    if d.k >= d.sched.len() || t < d.sched[d.k].0 {
                        break;
                    }
                    (d.exit, d.ix, d.sched[d.k].1)
                };
                self.ext.door_states[di].k += 1;
                if exit {
                    if ix < self.g.exits.len() {
                        self.ex_closed[ix] = if st3 == 0 { 1 } else { 0 };
                        ch = true;
                        // anyone already through the opening when it shuts is out
                        if st3 == 0 {
                            for i in 0..n {
                                if self.st[i] != 1 || self.place[i] != 0 {
                                    continue;
                                }
                                let g2 = self.cell_of(
                                    self.fl[i] as usize,
                                    self.x[i] as f64,
                                    self.y[i] as f64,
                                );
                                if g2 >= 0
                                    && self.g.exit_at[g2 as usize] == ix as i16
                                    && self.g.room_at[g2 as usize] < 0
                                {
                                    let e = &mut self.g.exits[ix];
                                    e.count += 1;
                                    e.last = t;
                                    if e.first < 0.0 {
                                        e.first = t;
                                    }
                                    if self.carry[i] >= 0 {
                                        if self.leave_at(i, t, ix as i32) {
                                            self.g.exits[ix].count += 1;
                                        }
                                    } else {
                                        self.retire(i, t, ix as i32);
                                    }
                                }
                            }
                        }
                    }
                } else if ix < self.g.doors.len() {
                    let o = &mut self.g.doors[ix];
                    o.closed = st3 == 0;
                    o.oneway = match st3 {
                        2 => 1,
                        3 => -1,
                        _ => o.oneway0,
                    };
                    ch = true;
                }
            }
        }
        if !ch {
            return;
        }
        let total = self.g.total;
        let mut b = vec![0u8; total];
        let mut any = false;
        for g2 in 0..total {
            let d = self.g.door_at[g2];
            if d >= 0 && self.g.doors[d as usize].closed {
                b[g2] = 1;
                any = true;
            }
        }
        let was_blocked = self.block.is_some();
        self.block = if any { Some(b) } else { None };
        let ne = self.g.exits.len();
        let seeds: Vec<Vec<usize>> = (0..ne)
            .map(|ei| {
                (0..total)
                    .filter(|&g| self.g.exit_at[g] == ei as i16)
                    .collect()
            })
            .collect();
        for c in 0..self.g.classes {
            for e in 0..ne {
                let d = self.g.field_b(&seeds[e], c, self.block.as_deref());
                self.g.fields[c][e] = d;
            }
        }
        if !self.acc.is_empty() {
            self.build_acc_fields();
        }
        self.build_lift_fields();
        self.room_fields.clear();
        self.point_fields.clear();
        self.portal_cache.clear();
        // the exit fields are new ones: progress along the old ones no longer counts (engine.js compares the arrays)
        for i in 0..n {
            if matches!(self.pin_f[i], Some(FRef::Exit(..))) {
                self.pin_f[i] = None;
            }
            // the lift fields are new ones too, unless no door was shut before or after
            if matches!(self.pin_f[i], Some(FRef::Elev(..)))
                && (self.grp_of(i) > 0 || self.block.is_some() || was_blocked)
            {
                self.pin_f[i] = None;
            }
        }
        for i in 0..n {
            if self.st[i] != 2
                && self.place[i] == 0
                && self.non_exit[i] == 0
                && !self.exit_ok(i, self.target[i] as usize)
            {
                let g2 = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
                if g2 >= 0 {
                    self.pick_exit(i, g2 as usize);
                }
            }
        }
        if ne > 1 {
            self.reassign(false);
        }
    }
    fn aware_of(&self, i: usize, k: usize, g: usize) -> bool {
        let tr = &self.ext.triggers[k];
        if tr.aware == 3 {
            return true;
        }
        let ri = self.g.room_at[g] as i32;
        if tr.aware == 1 {
            return ri >= 0 && ri == tr.room;
        }
        if tr.aware == 2 {
            return ri >= 0 && tr.room_mask.get(ri as usize).copied().unwrap_or(0) != 0;
        }
        let (xi, yi) = (self.x[i] as f64, self.y[i] as f64);
        self.fl[i] as usize == tr.floor
            && hypot(tr.x - xi, tr.y - yi) <= tr.r
            && self.clear_line(tr.floor, xi, yi, tr.x, tr.y, 0.05)
    }
    /// Triggers: a person who becomes aware of one may break off and follow its behaviour.
    fn step_triggers(&mut self, t: f64) {
        let nt = self.ext.triggers.len();
        for i in 0..self.n {
            if self.st[i] != 1
                || self.place[i] != 0
                || self.parked[i] != 0
                || self.role[i] == 1
                || self.carry[i] >= 0
                || self.claim[i] >= 0
            {
                continue;
            }
            let g = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
            if g < 0 {
                continue;
            }
            let g = g as usize;
            for k in 0..nt {
                let o = i * nt + k;
                let s3 = self.tr_state[o];
                let (from, until, delay, remain, infl, rank, beh, has_mask) = {
                    let tr = &self.ext.triggers[k];
                    (
                        tr.from,
                        tr.until,
                        tr.delay,
                        tr.remain,
                        tr.influence,
                        tr.rank,
                        tr.beh,
                        !tr.prof_mask.is_empty(),
                    )
                };
                if s3 >= 2 || t < from || (until > 0.0 && t > until) {
                    continue;
                }
                if has_mask
                    && self.ext.triggers[k]
                        .prof_mask
                        .get(self.prof[i] as usize)
                        .copied()
                        .unwrap_or(0)
                        == 0
                {
                    continue;
                }
                if s3 == 0 {
                    if self.aware_of(i, k, g) {
                        self.tr_state[o] = 1;
                        self.tr_when[o] = (t + delay.max(0.0)) as f32;
                    } else {
                        continue;
                    }
                }
                if t < self.tr_when[o] as f64 {
                    continue;
                }
                if !remain && !self.aware_of(i, k, g) {
                    self.tr_state[o] = 0;
                    continue;
                }
                let rank_ok = rank > self.cur_rank[i] || self.cur_rank[i] == NO_RANK;
                if !rank_ok
                    || !(infl >= 1.0 || self.rnd.next() < infl)
                    || !(beh >= 0 && (beh as usize) < self.ext.behaviours.len())
                {
                    self.tr_state[o] = 3;
                    continue;
                }
                self.tr_state[o] = 2;
                self.ext.triggers[k].used += 1;
                self.saved[i].push((self.bh[i], self.bs[i], self.goal_t[i], self.cur_rank[i]));
                self.leave_queue(i);
                self.bh[i] = beh as i16;
                self.bs[i] = 0;
                self.goal_t[i] = -1.0;
                self.cur_rank[i] = rank;
            }
        }
    }
    /// The histories as CSV text: (doors and exits, rooms, one line per person).
    pub fn history_csv(&self, profile_names: &[String]) -> (String, String, String) {
        let q = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
        let g = &self.g;
        let last = self.hist_exits.len().saturating_sub(1);
        let time = |i: usize| {
            if i == last && self.done {
                format!("{:.1}", self.t)
            } else {
                (i + 1).to_string()
            }
        };
        let mut d =
            String::from("\"People through each door and exit so far, each second\"\n\"Time s\"");
        for e in &g.exits {
            d.push(',');
            d.push_str(&q(&e.name));
        }
        for k in 0..g.doors.len() {
            d.push_str(&format!(",\"Door {}\"", k + 1));
        }
        d.push('\n');
        for (i, row) in self.hist_exits.iter().enumerate() {
            d.push_str(&time(i));
            for v in row.iter().chain(self.hist_doors[i].iter()) {
                d.push_str(&format!(",{v}"));
            }
            d.push('\n');
        }
        let mut r = String::from("\"People in each room, each second\"\n\"Time s\"");
        for room in &g.rooms {
            r.push(',');
            r.push_str(&q(&room.name));
        }
        r.push('\n');
        for (i, row) in self.hist_rooms.iter().enumerate() {
            r.push_str(&time(i));
            for v in row {
                r.push_str(&format!(",{v}"));
            }
            r.push('\n');
        }
        let mut p = String::from("\"Person\",\"Profile\",\"Started in\",\"Started moving s\",\"Out at s\",\"Exit\",\"Walked m\",\"Climbed or descended m\",\"Queuing s\",\"Ended\",\"FED\"\n");
        for i in 0..self.n {
            let out = self.st[i] == 2;
            let ex = self.out_exit[i];
            p.push_str(&format!(
                "{},{},{},{},{},{},{:.1},{:.1},{:.1},{},{}\n",
                i + 1,
                q(profile_names
                    .get(self.prof[i] as usize)
                    .map(|s| s.as_str())
                    .unwrap_or("")),
                q(g.rooms
                    .get(self.room0[i] as usize)
                    .map(|r| r.name.as_str())
                    .unwrap_or("")),
                if self.start[i].is_finite() {
                    format!("{:.1}", self.start[i])
                } else {
                    String::new()
                },
                if out {
                    format!("{:.1}", self.out_t[i])
                } else {
                    String::new()
                },
                q(if out && ex >= 0 {
                    g.exits
                        .get(ex as usize)
                        .map(|e| e.name.as_str())
                        .unwrap_or("")
                } else {
                    ""
                }),
                self.trav[i],
                self.climb[i],
                self.q_t[i],
                q(if out {
                    if ex >= 0 {
                        "out"
                    } else {
                        "left the model"
                    }
                } else if self.parked[i] != 0 {
                    "at a safe place"
                } else {
                    "still inside"
                }),
                if self.smoke.is_some() {
                    format!("{:.4}", self.fed[i])
                } else {
                    String::new()
                },
            ));
        }
        (d, r, p)
    }
    /// People who responded to each trigger.
    pub fn trigger_use(&self) -> Vec<u32> {
        self.ext.triggers.iter().map(|t| t.used).collect()
    }
    fn sample_hist(&mut self, recount: bool) {
        let g = &self.g;
        if self.hist_doors.len() >= 7200 || g.doors.len() + g.exits.len() + g.rooms.len() > 3000 {
            return;
        }
        if recount {
            for v in self.room_n.iter_mut() {
                *v = 0;
            }
            for i in 0..self.n {
                if self.st[i] != 2 && self.place[i] == 0 {
                    let c = self.cell_of(self.fl[i] as usize, self.x[i] as f64, self.y[i] as f64);
                    if c >= 0 && self.g.room_at[c as usize] >= 0 {
                        self.room_n[self.g.room_at[c as usize] as usize] += 1;
                    }
                }
            }
        }
        self.hist_doors
            .push(self.g.doors.iter().map(|d| d.count).collect());
        self.hist_exits
            .push(self.g.exits.iter().map(|d| d.count).collect());
        self.hist_rooms
            .push(self.room_n.iter().map(|&v| v as i32).collect());
    }
    /// Someone shoved out through an exit that is closed is put back inside.
    fn shut_out(&mut self, i: usize) -> bool {
        let (mut be, mut bd) = (-1i64, f64::INFINITY);
        for e in 0..self.g.exits.len() {
            if self.g.exits[e].floor != self.fl[i] as usize {
                continue;
            }
            let d = line_dist(&self.g.exits[e], self.x[i] as f64, self.y[i] as f64);
            if d < bd {
                bd = d;
                be = e as i64;
            }
        }
        if be < 0 || self.ex_closed[be as usize] == 0 {
            return false;
        }
        self.step_back_in(i);
        true
    }
    /// An exit reached by someone carrying a person: the person is out; the helper goes back for the next.
    fn leave_at(&mut self, i: usize, t: f64, ex: i32) -> bool {
        let c = self.carry[i];
        if c >= 0 {
            self.retire(c as usize, t, ex);
            self.detach(i);
            if self.open_client(i) {
                self.step_back_in(i);
                return false;
            }
        }
        self.retire(i, t, ex);
        true
    }
    fn step_back_in(&mut self, i: usize) {
        let g = &self.g;
        let f = self.fl[i] as usize;
        let ci = ((self.x[i] as f64 - g.x0) / g.cell).floor() as i64;
        let cj = ((self.y[i] as f64 - g.y0) / g.cell).floor() as i64;
        let (mut best, mut bd) = (-1i64, i64::MAX);
        for dj in -12i64..=12 {
            for di in -12i64..=12 {
                let (ii, jj) = (ci + di, cj + dj);
                if ii < 0 || jj < 0 || ii >= g.nx as i64 || jj >= g.ny as i64 {
                    continue;
                }
                let q = f * g.n + jj as usize * g.nx + ii as usize;
                if g.walk[q] == 0
                    || g.room_at[q] < 0
                    || g.exit_at[q] >= 0
                    || g.door_at[q] >= 0
                    || (g.wd[q] as f64) < self.rad[i] as f64 + 0.05
                {
                    continue;
                }
                let d = di * di + dj * dj;
                if d < bd {
                    bd = d;
                    best = q as i64;
                }
            }
        }
        if best < 0 {
            return;
        }
        let c0 = best as usize - f * g.n;
        let (ii, jj) = (c0 % g.nx, c0 / g.nx);
        self.x[i] = (g.x0 + (ii as f64 + 0.5) * g.cell) as f32;
        self.y[i] = (g.y0 + (jj as f64 + 0.5) * g.cell) as f32;
        self.vx[i] = 0.0;
        self.vy[i] = 0.0;
    }
    fn smoke_time(&mut self, t: f64) {
        let tt = &self.smoke.as_ref().unwrap().times;
        let last = tt.len() - 1;
        if t <= tt[0] {
            self.smoke_ix = 0;
            self.smoke_w = 0.0;
            return;
        }
        if t >= tt[last] {
            self.smoke_ix = last - 1;
            self.smoke_w = 1.0;
            return;
        }
        let (mut lo, mut hi) = (0usize, last);
        while hi - lo > 1 {
            let mid = (lo + hi) >> 1;
            if tt[mid] <= t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.smoke_ix = lo;
        self.smoke_w = (t - tt[lo]) / (tt[lo + 1] - tt[lo]).max(1e-9);
    }
    fn smoke_at(&self, q: usize, f: usize, px: f64, py: f64) -> Option<f64> {
        let list = self.smoke_by.get(q)?.get(f)?;
        if list.is_empty() {
            return None;
        }
        let sm = self.smoke.as_ref().unwrap();
        let (mut a1, mut a2, mut a3) = (-1i64, -1i64, -1i64);
        let (mut d1, mut d2, mut d3) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
        for (k, &di) in list.iter().enumerate() {
            let d = &sm.dev[di];
            let dd = (d.x - px) * (d.x - px) + (d.y - py) * (d.y - py);
            if dd < d1 {
                a3 = a2;
                d3 = d2;
                a2 = a1;
                d2 = d1;
                a1 = k as i64;
                d1 = dd;
            } else if dd < d2 {
                a3 = a2;
                d3 = d2;
                a2 = k as i64;
                d2 = dd;
            } else if dd < d3 {
                a3 = k as i64;
                d3 = dd;
            }
        }
        let (mut s, mut w) = (0.0, 0.0);
        for (k, dd) in [(a1, d1), (a2, d2), (a3, d3)] {
            if k < 0 {
                continue;
            }
            let v = &sm.dev[list[k as usize]].v;
            let val = v[self.smoke_ix] + (v[self.smoke_ix + 1] - v[self.smoke_ix]) * self.smoke_w;
            if dd < 1e-6 {
                return Some(val);
            }
            let wk = 1.0 / dd;
            s += wk * val;
            w += wk;
        }
        if w != 0.0 {
            Some(s / w)
        } else {
            None
        }
    }
    fn smoke_step(&mut self, t: f64) {
        let dtm = (t - self.last_smoke) / 60.0;
        self.last_smoke = t;
        self.smoke_time(t);
        let (slow, fed) = {
            let sm = self.smoke.as_ref().unwrap();
            (sm.slow, sm.fed)
        };
        for i in 0..self.n {
            if self.st[i] == 2 || self.place[i] == 3 || self.place[i] == 5 {
                continue;
            }
            let (mut px, mut py, mut pf) =
                (self.x[i] as f64, self.y[i] as f64, self.fl[i] as usize);
            if self.place[i] == 1 {
                let q = self.link_pos(i);
                px = q.0;
                py = q.1;
                pf = q.2;
            }
            if let Some(o2lim) = fed {
                // Purser's FED as FDS computes it (FDS User's Guide, NIST SP 1019)
                let co = self.smoke_at(1, pf, px, py);
                let co2 = self.smoke_at(2, pf, px, py);
                let o2 = self.smoke_at(3, pf, px, py);
                let hv = (0.1903 * co2.map(|v| v * 100.0).unwrap_or(0.0) + 2.0004).exp() / 7.1;
                let mut d = match co {
                    Some(c) if c > 0.0 => 2.764e-5 * (c * 1e6).powf(1.036) * dtm * hv,
                    _ => 0.0,
                };
                if let Some(o) = o2 {
                    if o * 100.0 < o2lim {
                        d += dtm / (8.13 - 0.54 * (20.9 - o * 100.0)).exp();
                    }
                }
                self.fed[i] = (self.fed[i] as f64 + d) as f32;
            }
            if let Some((v1, vend, vmin)) = slow {
                if self.role[i] != 1 {
                    let vis = self.smoke_at(0, pf, px, py);
                    let own = if self.role[i] == 2 && self.carry[i] >= 0 {
                        self.v0[i] as f64
                    } else if self.v0own[i] != 0.0 {
                        self.v0own[i] as f64
                    } else {
                        self.v0[i] as f64
                    };
                    match vis {
                        Some(vis) if vis < v1 && own > vmin => {
                            let v = if vis <= vend {
                                vmin
                            } else {
                                vmin + (own - vmin) * (vis - vend) / (v1 - vend)
                            };
                            self.vmul[i] = (v.max(vmin) / own.max(0.05)).min(1.0) as f32;
                        }
                        _ => self.vmul[i] = 1.0,
                    }
                }
            }
        }
    }
    fn spread_awareness(&mut self, t: f64) {
        const B: f64 = 2.0;
        let (x0, y0) = (self.g.x0, self.g.y0);
        let mut mov: std::collections::HashMap<(i8, i64, i64), Vec<usize>> = Default::default();
        for j in 0..self.n {
            if self.st[j] != 1 || self.place[j] != 0 || self.parked[j] != 0 {
                continue;
            }
            let k = (
                self.fl[j],
                ((self.y[j] as f64 - y0) / B).floor() as i64,
                ((self.x[j] as f64 - x0) / B).floor() as i64,
            );
            mov.entry(k).or_default().push(j);
        }
        let reach = (self.spread_r / B).ceil() as i64;
        let r2 = self.spread_r * self.spread_r;
        for i in 0..self.n {
            if self.aware[i] != 0 || self.st[i] != 0 {
                continue;
            }
            let bi = ((self.x[i] as f64 - x0) / B).floor() as i64;
            let bj = ((self.y[i] as f64 - y0) / B).floor() as i64;
            let mut seen = false;
            'f: for dj in -reach..=reach {
                for di in -reach..=reach {
                    let Some(list) = mov.get(&(self.fl[i], bj + dj, bi + di)) else {
                        continue;
                    };
                    for &j in list {
                        let (dx, dy) = (
                            self.x[j] as f64 - self.x[i] as f64,
                            self.y[j] as f64 - self.y[i] as f64,
                        );
                        if dx * dx + dy * dy <= r2 {
                            seen = true;
                            break 'f;
                        }
                    }
                }
            }
            if seen {
                self.aware[i] = 1;
                self.start[i] = (self.start[i] as f64).min(t + self.pre[i] as f64) as f32;
            }
        }
    }
}

const NO_RANK: i32 = -1_000_000_000;
/// m: within this distance and with a clear straight line, a person walks straight to a point
const SEE_R: f64 = 8.0;
fn js_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}
fn fruin_d(lx: f64, ly: f64) -> f64 {
    let r1 = ((lx * lx) / 1.2034 + (ly * ly) / 0.8354).sqrt();
    let c0 = if r1 >= 1.0 { 0 } else { 1 };
    let q0 = if c0 == 1 {
        r1
    } else {
        ((lx * lx) / 2.3226 + (ly * ly) / 1.1385).sqrt()
    };
    let q1 = if c0 == 1 {
        ((lx * lx) / 0.4096 + (ly * ly) / 0.3721).sqrt()
    } else {
        r1
    };
    let d0 = FRUIN[c0][2];
    let d1 = FRUIN[c0 + 1][2];
    let d = if q1 == q0 {
        d0
    } else {
        d0 + (1.0 - q0) * (d1 - d0) / (q1 - q0)
    };
    d.clamp(0.0, 10.0)
}
fn crosses(ax: f64, ay: f64, bx: f64, by: f64, s: &Opening) -> bool {
    let (cx, cy) = (s.a[0], s.a[1]);
    let (ex, ey) = (s.b[0] - cx, s.b[1] - cy);
    let (fx, fy) = (bx - ax, by - ay);
    let den = fx * ey - fy * ex;
    if den.abs() < 1e-12 {
        return false;
    }
    let t = ((cx - ax) * ey - (cy - ay) * ex) / den;
    let u = ((cx - ax) * fy - (cy - ay) * fx) / den;
    (0.0..=1.0).contains(&t) && (-0.05..=1.05).contains(&u)
}
fn fits(o: &Opening, px: f64, py: f64, r: f64) -> bool {
    let (ax, ay) = (o.a[0], o.a[1]);
    let (ux, uy) = (o.b[0] - ax, o.b[1] - ay);
    let l = hypot(ux, uy);
    if l < 1e-6 {
        return true;
    }
    let (qx, qy) = (px - ax, py - ay);
    let s2 = (qx * ux + qy * uy) / l;
    let dn = (qx * uy - qy * ux).abs() / l;
    if dn >= r {
        return true;
    }
    s2 >= r.min(l / 2.0) && s2 <= l - r.min(l / 2.0)
}
fn line_dist(o: &Opening, px: f64, py: f64) -> f64 {
    let (ax, ay) = (o.a[0], o.a[1]);
    let (ux, uy) = (o.b[0] - ax, o.b[1] - ay);
    let mut l = hypot(ux, uy);
    if l == 0.0 {
        l = 1.0;
    }
    ((px - ax) * uy - (py - ay) * ux).abs() / l
}
fn sample_speed(rnd: &mut Rng, p: &Prof) -> f64 {
    let vr = p.vary.clamp(0.0, 80.0) / 100.0;
    if p.normal {
        let u1 = rnd.next().max(1e-9);
        let u2 = rnd.next();
        let mut z = (-2.0 * u1.ln()).sqrt() * (6.283185307 * u2).cos();
        z = z.clamp(-2.0, 2.0);
        return (p.speed * (1.0 + vr * z / 2.0)).max(0.1);
    }
    (p.speed * (1.0 + vr * (2.0 * rnd.next() - 1.0))).max(0.1)
}
fn allocate(rnd: &mut Rng, l: usize, mix: &[(usize, f64)]) -> Vec<usize> {
    let want: Vec<(usize, f64)> = mix.iter().map(|e| (e.0, l as f64 * e.1)).collect();
    let mut got: Vec<(usize, usize)> = want.iter().map(|e| (e.0, e.1.floor() as usize)).collect();
    let mut used: usize = got.iter().map(|e| e.1).sum();
    let mut order: Vec<(usize, f64)> = want
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e.1 - e.1.floor()))
        .collect();
    order.sort_by(|a, b| {
        (b.1 - a.1)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut k = 0;
    while used < l && !order.is_empty() {
        got[order[k % order.len()].0].1 += 1;
        used += 1;
        k += 1;
    }
    let mut out = vec![];
    for (ix, cnt) in got {
        for _ in 0..cnt {
            out.push(ix);
        }
    }
    let mut i = out.len();
    while i > 1 {
        i -= 1;
        let j = (rnd.next() * (i + 1) as f64) as usize;
        out.swap(i, j);
    }
    out
}

/// Start a run the way the web app does: each room's load from its use, plus the people placed one by one with the
/// People tool (`model.people`: floor, x, y, profile), who go at the end of their room's block with their own start
/// point and profile. A placed person standing in no room is left out and reported.
/// Apply the project's active scenario (exits blocked, movement model, extra pre-movement), as the web app's
/// applyScenario does. Returns the scenario, if one is active.
fn apply_scenario(mv: &mut Value) -> Option<Value> {
    let id = mv
        .get("activeScenario")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return None;
    }
    let sc = arr(mv, "scenarios")
        .into_iter()
        .find(|q| st(q, "id") == id)?
        .clone();
    let blocked: Vec<String> = sc
        .get("blocked")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if !blocked.is_empty() {
        if let Some(ex) = mv.get_mut("exits").and_then(|v| v.as_array_mut()) {
            ex.retain(|e| !blocked.iter().any(|b| b == st(e, "id")));
        }
    }
    let mode = st(&sc, "mode").to_string();
    if !mode.is_empty() {
        mv["params"]["mode"] = Value::from(mode);
    }
    let extra = num(&sc, "extraPre").unwrap_or(0.0);
    if extra > 0.0 {
        if let Some(ps) = mv.get_mut("profiles").and_then(|v| v.as_array_mut()) {
            for p in ps.iter_mut() {
                let a = num(p, "preMin").unwrap_or(0.0) + extra;
                let b = num(p, "preMax").unwrap_or(0.0) + extra;
                p["preMin"] = Value::from(a);
                p["preMax"] = Value::from(b);
                if let Some(m) = num(p, "preMean") {
                    if m > 0.0 {
                        p["preMean"] = Value::from(m + extra);
                    }
                }
            }
        }
    }
    Some(sc)
}
/// People arriving over time in each room: (count, rate, from, profile index).
fn arrivals_of(mv: &Value, profiles: &[Value]) -> Vec<Option<(usize, f64, f64, usize)>> {
    arr(mv, "rooms")
        .iter()
        .map(|r| {
            let a = r.get("arrivals")?;
            let c = num(a, "count").unwrap_or(0.0);
            if !(c > 0.0) {
                return None;
            }
            let rate = num(a, "rate").filter(|v| *v > 0.0).unwrap_or(1.0);
            let from = num(a, "from").unwrap_or(0.0).max(0.0);
            let pix = profiles
                .iter()
                .position(|p| st(p, "id") == st(a, "profile"))
                .unwrap_or(0);
            Some((c as usize, rate, from, pix))
        })
        .collect()
}
/// What the engine gets for the optional features, from the project (the web app's buildExt).
fn ext_of(
    mv: &Value,
    sc: Option<&Value>,
    profiles: &[Value],
    base: &[u32],
    extra_n: &[usize],
    loads: &[u32],
    arr_v: &[Option<(usize, f64, f64, usize)>],
    notes: &mut Vec<String>,
) -> Option<Ext> {
    let mut ext = Ext {
        assist_to: -1,
        ..Default::default()
    };
    let mut any = false;
    let rooms = arr(mv, "rooms");
    let exits = arr(mv, "exits");
    let room_ix = |id: &str| {
        rooms
            .iter()
            .position(|r| st(r, "id") == id)
            .map(|k| k as i32)
            .unwrap_or(-1)
    };
    let exit_ix = |id: &str| exits.iter().position(|e| st(e, "id") == id);
    let mut used: Vec<String> = profiles
        .iter()
        .map(|p| st(p, "behaviour").to_string())
        .filter(|s| !s.is_empty())
        .collect();
    // behaviours handed out by a trigger or reached by a "switch behaviour" step
    for t in arr(mv, "triggers") {
        if st(t, "act") == "behaviour" && !st(t, "behaviour").is_empty() {
            used.push(st(t, "behaviour").to_string());
        }
    }
    for _ in 0..6 {
        let mut grew = false;
        for b in arr(mv, "behaviours") {
            if !used.iter().any(|u| u == st(b, "id")) {
                continue;
            }
            for q in arr(b, "steps") {
                let to = st(q, "to");
                if st(q, "t") == "behaviour" && !to.is_empty() && !used.iter().any(|u| u == to) {
                    used.push(to.to_string());
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    let fl_ix = |id: &str| {
        arr(mv, "floors")
            .iter()
            .position(|f| st(f, "id") == id)
            .unwrap_or(0)
    };
    let queue_ids: Vec<String> = arr(mv, "queues")
        .iter()
        .map(|q| st(q, "id").to_string())
        .collect();
    if !used.is_empty() {
        for b in arr(mv, "behaviours") {
            let id = st(b, "id").to_string();
            if !used.contains(&id) {
                continue;
            }
            let name = st(b, "name").to_string();
            let mut steps = vec![];
            for q in b
                .get("steps")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let t = st(&q, "t");
                let step = match t {
                    "room" => {
                        let r = room_ix(st(&q, "room"));
                        if r < 0 {
                            notes.push(format!(
                                "{name}: a \"go to a room\" step has no room, so it is skipped."
                            ));
                        }
                        Step {
                            t: StepKind::Room,
                            room: r,
                            ..Default::default()
                        }
                    }
                    "exits" => {
                        let ex: Vec<usize> = q
                            .get("exits")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().and_then(exit_ix))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if ex.is_empty() {
                            notes.push(format!("{name}: none of its listed exits is open{}, so its people use any exit.", if sc.is_some() { " in this scenario" } else { "" }));
                            Step {
                                t: StepKind::Exit,
                                ..Default::default()
                            }
                        } else {
                            Step {
                                t: StepKind::Exits,
                                exits: ex,
                                ..Default::default()
                            }
                        }
                    }
                    "wait" => Step {
                        t: StepKind::Wait,
                        s: num(&q, "s").unwrap_or(0.0),
                        ..Default::default()
                    },
                    "stay" => Step {
                        t: StepKind::Stay,
                        ..Default::default()
                    },
                    "remove" => Step {
                        t: StepKind::Remove,
                        ..Default::default()
                    },
                    "exit" => Step {
                        t: StepKind::Exit,
                        ..Default::default()
                    },
                    "point" => Step {
                        t: StepKind::Point,
                        floor: fl_ix(st(&q, "floor")),
                        x: num(&q, "x").unwrap_or(0.0),
                        y: num(&q, "y").unwrap_or(0.0),
                        r: match num(&q, "r") {
                            Some(r) if r > 0.0 => r,
                            _ => 0.5,
                        },
                        ..Default::default()
                    },
                    "until" => Step {
                        t: StepKind::Until,
                        s: num(&q, "s").unwrap_or(0.0).max(0.0),
                        ..Default::default()
                    },
                    "queue" => {
                        let qs: Vec<usize> = arr(&q, "queues")
                            .iter()
                            .filter_map(|v| {
                                v.as_str()
                                    .and_then(|id| queue_ids.iter().position(|u| u == id))
                            })
                            .collect();
                        if qs.is_empty() {
                            notes.push(format!(
                                "{name}: a \"join a queue\" step has no queue, so it is skipped."
                            ));
                        }
                        Step {
                            t: StepKind::Queue,
                            queues: qs,
                            ..Default::default()
                        }
                    }
                    "seat" => Step {
                        t: StepKind::Seat,
                        set: st(&q, "set").to_string(),
                        ..Default::default()
                    },
                    "unseat" => Step {
                        t: StepKind::Unseat,
                        ..Default::default()
                    },
                    "resume" => Step {
                        t: StepKind::Resume,
                        ..Default::default()
                    },
                    "behaviour" => Step {
                        t: StepKind::Beh,
                        to: -1,
                        to_id: st(&q, "to").to_string(),
                        ..Default::default()
                    },
                    "profile" => {
                        let k = profiles
                            .iter()
                            .position(|p| st(p, "id") == st(&q, "to") && !st(&q, "to").is_empty())
                            .map(|k| k as i32)
                            .unwrap_or(-1);
                        if k < 0 {
                            notes.push(format!(
                                "{name}: a \"change profile\" step has no profile, so it is skipped."
                            ));
                        }
                        Step {
                            t: StepKind::Profile,
                            to: k,
                            ..Default::default()
                        }
                    }
                    "speed" => {
                        let val = num(&q, "val").unwrap_or(0.0);
                        if st(&q, "mode") == "v" {
                            Step {
                                t: StepKind::Speed,
                                v: val,
                                ..Default::default()
                            }
                        } else {
                            Step {
                                t: StepKind::Speed,
                                mul: val,
                                ..Default::default()
                            }
                        }
                    }
                    _ => Step {
                        t: StepKind::Skip,
                        ..Default::default()
                    },
                };
                steps.push(step);
            }
            ext.behaviours.push(Behaviour { id, steps });
        }
        ext.counterflow = true;
        any = true;
    }
    if profiles
        .iter()
        .any(|p| matches!(st(p, "assist"), "needs" | "gives"))
    {
        let to = mv.get("assist").map(|a| st(a, "to")).unwrap_or("");
        ext.assist_to = if to.is_empty() { -1 } else { room_ix(to) };
        ext.counterflow = true;
        any = true;
    }
    let alarms_on = sc
        .map(|s| s.get("alarms").and_then(|v| v.as_bool()) != Some(false))
        .unwrap_or(true);
    if alarms_on {
        if let Some(al) = mv.get("alarm") {
            let by: Vec<f64> = arr(mv, "floors")
                .iter()
                .map(|f| {
                    al.get("by")
                        .and_then(|b| num(b, st(f, "id")))
                        .unwrap_or(0.0)
                })
                .collect();
            if by.iter().any(|v| *v > 0.0) {
                ext.alarm = Some(by);
                let sp = num(al, "spread").unwrap_or(0.0);
                if sp > 0.0 {
                    ext.spread = sp;
                }
                any = true;
            }
        }
    }
    if arr_v.iter().any(|a| a.is_some()) {
        let mut k = 0usize;
        for (ri, &l) in base.iter().enumerate() {
            if let Some((count, rate, from, _)) = arr_v[ri] {
                ext.arrivals.push(Arrival {
                    first: k + l as usize + extra_n[ri],
                    count,
                    rate,
                    from,
                });
            }
            k += loads[ri] as usize;
        }
        any = true;
    }
    let smoke_on = sc
        .map(|s| s.get("smoke").and_then(|v| v.as_bool()) != Some(false))
        .unwrap_or(true);
    if let (true, Some(sm)) = (smoke_on, mv.get("smoke").filter(|v| v.is_object())) {
        let on = sm.get("on").and_then(|v| v.as_bool()) != Some(false);
        let fed_on = sm.get("fedOn").and_then(|v| v.as_bool()) != Some(false);
        let slow_on = sm.get("slowOn").and_then(|v| v.as_bool()) == Some(true);
        let v1 = num(sm, "v1").filter(|v| *v > 0.0).unwrap_or(3.0);
        let v0 = num(sm, "v0");
        let vmin = num(sm, "vmin").filter(|v| *v > 0.0).unwrap_or(0.2);
        let o2lim = num(sm, "o2lim").filter(|v| *v > 0.0).unwrap_or(19.5);
        let times: Vec<f64> = sm
            .get("times")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_default();
        let devs = arr(sm, "dev");
        if on && !devs.is_empty() && times.len() >= 2 && (fed_on || (slow_on && v0.is_some())) {
            let fz: Vec<f64> = arr(mv, "floors")
                .iter()
                .map(|f| num(f, "z").unwrap_or(0.0))
                .collect();
            let (dx, dy, dz) = (
                num(sm, "dx").unwrap_or(0.0),
                num(sm, "dy").unwrap_or(0.0),
                num(sm, "dz").unwrap_or(0.0),
            );
            let mut dev = vec![];
            let mut outside = 0;
            for d in devs {
                let q = match st(d, "q") {
                    "vis" => 0u8,
                    "co" => 1,
                    "co2" => 2,
                    "o2" => 3,
                    _ => continue,
                };
                let Some(v) = sm
                    .get("vals")
                    .and_then(|vv| vv.get(st(d, "id")))
                    .and_then(|a| a.as_array())
                else {
                    continue;
                };
                if v.len() != times.len() {
                    continue;
                }
                let z = num(d, "z").unwrap_or(0.0) + dz;
                let mut f: i64 = -1;
                for (k, zz) in fz.iter().enumerate() {
                    if *zz <= z + 0.01 {
                        f = k as i64;
                    }
                }
                if f < 0 {
                    outside += 1;
                    continue;
                }
                dev.push(SmokeDev {
                    x: num(d, "x").unwrap_or(0.0) + dx,
                    y: num(d, "y").unwrap_or(0.0) + dy,
                    floor: f as usize,
                    q,
                    v: v.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect(),
                });
            }
            if outside > 0 {
                notes.push(format!("{outside} smoke device{} below the lowest floor and {} left out. Check the Z offset on Fire & smoke.", if outside > 1 { "s sit" } else { " sits" }, if outside > 1 { "were" } else { "was" }));
            }
            if !dev.is_empty() {
                let slow = match v0 {
                    Some(v0) if slow_on && v1 > v0 => Some((v1, v0, vmin)),
                    _ => None,
                };
                ext.smoke = Some(Smoke {
                    dev,
                    times,
                    slow,
                    fed: if fed_on { Some(o2lim) } else { None },
                });
                any = true;
            }
        }
    }
    // second set: queues, places, timetables, triggers (features2.js extend)
    for q in arr(mv, "queues") {
        ext.queues.push(QueueDef {
            floor: fl_ix(st(q, "floor")),
            path: arr(q, "path")
                .iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
                })
                .collect(),
            services: arr(q, "services")
                .iter()
                .map(|v| {
                    (
                        num(v, "x").unwrap_or(0.0),
                        num(v, "y").unwrap_or(0.0),
                        num(v, "s").unwrap_or(0.0),
                    )
                })
                .collect(),
            spacing: num(q, "spacing").unwrap_or(0.0),
        });
    }
    for p in arr(mv, "places") {
        ext.targets.push(Target {
            floor: fl_ix(st(p, "floor")),
            x: num(p, "x").unwrap_or(0.0),
            y: num(p, "y").unwrap_or(0.0),
            set: st(p, "set").to_string(),
            prio: num(p, "prio").unwrap_or(0.0),
        });
    }
    let state_ix = |v: &str| match v {
        "closed" => 0u8,
        "fwd" => 2,
        "rev" => 3,
        _ => 1,
    };
    let sched_of = |d: &Value, exit: bool| -> Vec<(f64, u8)> {
        arr(d, "sched")
            .iter()
            .filter_map(|q| {
                let a = q.as_array()?;
                let st3 = state_ix(a.get(1)?.as_str()?);
                Some((a.first()?.as_f64()?, if exit && st3 != 0 { 1 } else { st3 }))
            })
            .collect()
    };
    for (ix, d) in arr(mv, "doors").iter().enumerate() {
        let sched = sched_of(d, false);
        if !sched.is_empty() {
            ext.door_states.push(DoorState {
                exit: false,
                ix,
                sched,
                k: 0,
            });
        }
    }
    for (ix, d) in arr(mv, "doors").iter().enumerate() {
        if let Some(a) = d.get("accept").and_then(|v| v.as_array()) {
            let ps: Vec<usize> = a
                .iter()
                .filter_map(|v| {
                    v.as_str()
                        .and_then(|id| profiles.iter().position(|p| st(p, "id") == id))
                })
                .collect();
            if ps.len() < profiles.len() {
                ext.door_accept.push((ix, ps));
            }
        }
    }
    for (ix, d) in exits.iter().enumerate() {
        let sched = sched_of(d, true);
        if !sched.is_empty() {
            ext.door_states.push(DoorState {
                exit: true,
                ix,
                sched,
                k: 0,
            });
        }
    }
    for (k, t) in arr(mv, "triggers").iter().enumerate() {
        let tname = st(t, "name").to_string();
        let f = fl_ix(st(t, "floor"));
        let (x, y) = (num(t, "x").unwrap_or(0.0), num(t, "y").unwrap_or(0.0));
        let beh: i32;
        if st(t, "act") == "behaviour" {
            match ext
                .behaviours
                .iter()
                .position(|b| b.id == st(t, "behaviour"))
            {
                Some(b) => beh = b as i32,
                None => {
                    notes.push(format!(
                        "{tname}: it has no behaviour to hand out, so it is left out."
                    ));
                    continue;
                }
            }
        } else {
            let wr = num(t, "waitR").unwrap_or(0.0);
            ext.behaviours.push(Behaviour {
                id: format!("__trigger{k}"),
                steps: vec![
                    Step {
                        t: StepKind::Point,
                        floor: f,
                        x,
                        y,
                        r: if wr > 0.0 { wr } else { 1.0 },
                        ..Default::default()
                    },
                    Step {
                        t: StepKind::Wait,
                        s: num(t, "waitS").unwrap_or(0.0),
                        ..Default::default()
                    },
                    Step {
                        t: StepKind::Resume,
                        ..Default::default()
                    },
                ],
            });
            beh = ext.behaviours.len() as i32 - 1;
        }
        let profs: Vec<usize> = arr(t, "profiles")
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .and_then(|id| profiles.iter().position(|p| st(p, "id") == id))
            })
            .collect();
        let aware = match st(t, "aware") {
            "room" => 1u8,
            "rooms" => 2,
            "all" => 3,
            _ => 0,
        };
        ext.triggers.push(Trigger {
            floor: f,
            x,
            y,
            aware,
            r: num(t, "r").unwrap_or(0.0),
            rooms: if aware == 2 {
                Some(
                    arr(t, "rooms")
                        .iter()
                        .filter_map(|v| {
                            v.as_str()
                                .map(room_ix)
                                .filter(|&r| r >= 0)
                                .map(|r| r as usize)
                        })
                        .collect(),
                )
            } else {
                None
            },
            from: num(t, "from").unwrap_or(0.0),
            until: num(t, "until").unwrap_or(0.0),
            influence: num(t, "influence").unwrap_or(100.0) / 100.0,
            delay: num(t, "delay").unwrap_or(0.0),
            rank: num(t, "rank").unwrap_or(0.0) as i32,
            profiles: if profs.is_empty() { None } else { Some(profs) },
            beh,
            remain: t.get("remain").and_then(|v| v.as_bool()).unwrap_or(false),
            ..Default::default()
        });
    }
    let ids: Vec<String> = ext.behaviours.iter().map(|b| b.id.clone()).collect();
    for b in ext.behaviours.iter_mut() {
        for q in b.steps.iter_mut() {
            if q.t == StepKind::Beh {
                q.to = ids
                    .iter()
                    .position(|u| *u == q.to_id)
                    .map(|k| k as i32)
                    .unwrap_or(-1);
            }
        }
    }
    if !ext.queues.is_empty() || !ext.targets.is_empty() || !ext.triggers.is_empty() {
        ext.counterflow = true;
    }
    if !ext.queues.is_empty()
        || !ext.targets.is_empty()
        || !ext.triggers.is_empty()
        || !ext.door_states.is_empty()
        || !ext.door_accept.is_empty()
    {
        any = true;
    }
    if any {
        Some(ext)
    } else {
        None
    }
}

pub fn start(m: &Model) -> Result<Sim, String> {
    let mut mv = serde_json::to_value(m).map_err(|e| e.to_string())?;
    let sc = apply_scenario(&mut mv);
    let g = if sc.is_some() {
        let m2: Model = serde_json::from_value(mv.clone()).map_err(|e| e.to_string())?;
        build(&m2)?
    } else {
        build(m)?
    };
    let profiles: Vec<Value> = mv["profiles"].as_array().cloned().unwrap_or_default();
    let base: Vec<u32> = g.rooms.iter().map(|r| r.load).collect();
    let fids: Vec<String> = arr(&mv, "floors")
        .iter()
        .map(|f| st(f, "id").to_string())
        .collect();
    let mut extra: Vec<Vec<([f64; 3], usize)>> = vec![vec![]; g.rooms.len()];
    let mut lost = 0;
    for p in arr(&mv, "people") {
        let (Some(x), Some(y)) = (num(p, "x"), num(p, "y")) else {
            continue;
        };
        let f = fids.iter().position(|q| q == st(p, "floor")).unwrap_or(0);
        let mut best: i64 = -1;
        let mut ba = f64::INFINITY;
        for (ri, r) in g.rooms.iter().enumerate() {
            if r.floor == f && point_in_poly(x, y, &r.pts) && r.area < ba {
                ba = r.area;
                best = ri as i64;
            }
        }
        if best < 0 {
            lost += 1;
            continue;
        }
        let pix = profiles
            .iter()
            .position(|q| st(q, "id") == st(p, "profile"))
            .unwrap_or(0);
        extra[best as usize].push(([x, y, f as f64], pix));
    }
    let arr_v = arrivals_of(&mv, &profiles);
    let mut opts = Opts::default();
    let placed = extra.iter().any(|e| !e.is_empty());
    if placed || arr_v.iter().any(|a| a.is_some()) {
        let (mut pos, mut pr) = (vec![], vec![]);
        for (ri, &l) in base.iter().enumerate() {
            for _ in 0..l {
                pos.push(None);
                pr.push(None);
            }
            for (q, pix) in &extra[ri] {
                pos.push(Some(*q));
                pr.push(Some(*pix));
            }
            if let Some((count, _, _, pix)) = arr_v.get(ri).copied().flatten() {
                for _ in 0..count {
                    pos.push(None);
                    pr.push(Some(pix));
                }
            }
        }
        opts = Opts {
            ext: None,
            positions: if placed { Some(pos) } else { None },
            profiles: Some(pr),
        };
    }
    let loads: Vec<u32> = base
        .iter()
        .enumerate()
        .map(|(ri, l)| {
            l + extra[ri].len() as u32
                + arr_v
                    .get(ri)
                    .copied()
                    .flatten()
                    .map(|a| a.0 as u32)
                    .unwrap_or(0)
        })
        .collect();
    let mut notes = vec![];
    let extra_n: Vec<usize> = extra.iter().map(|e| e.len()).collect();
    opts.ext = ext_of(
        &mv,
        sc.as_ref(),
        &profiles,
        &base,
        &extra_n,
        &loads,
        &arr_v,
        &mut notes,
    );
    let mut sim = Sim::new(g, &profiles, &loads, &opts);
    sim.warnings.extend(notes);
    if lost > 0 {
        sim.warnings.push(format!(
            "{lost} placed {} outside every room and {} left out. Move them into a room.",
            if lost > 1 {
                "people stand"
            } else {
                "person stands"
            },
            if lost > 1 { "were" } else { "was" }
        ));
    }
    Ok(sim)
}

/// Run an agent engine on a model to the end (or `max_t` seconds), steps of 0.05 s as the web app.
pub fn run(m: &Model, max_t: f64) -> Result<Sim, String> {
    let mut sim = start(m)?;
    while !sim.done && sim.t < max_t {
        sim.step(0.05);
    }
    Ok(sim)
}
