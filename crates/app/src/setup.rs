//! Set-up screens for the optional features: occupant profiles (behaviour, help to move, groups, pre-movement),
//! behaviours, assisted evacuation, alarms by floor, smoke from an FDS run, scenarios and repeated runs.
//! Everything is stored in the project JSON with the same keys as the web app, so a file set up in either app
//! opens and runs the same in the other.
use crate::app::App;
use egui::{Color32, RichText};
use es_core::Model;
use es_engines::agents::Sim;
use serde_json::{json, Map, Value};

const STEP_KINDS: [(&str, &str); 15] = [
    ("exit", "Go to the quickest exit"),
    ("exits", "Go to one of these exits"),
    ("room", "Go to a room"),
    ("wait", "Wait"),
    ("stay", "Stay there (a safe place)"),
    ("remove", "Leave the model here"),
    ("point", "Go to a point"),
    ("until", "Wait until a set time"),
    ("queue", "Join a queue"),
    ("seat", "Go to a free place"),
    ("unseat", "Give up the place"),
    ("behaviour", "Switch to another behaviour"),
    ("profile", "Change profile"),
    ("speed", "Change walking speed"),
    ("resume", "Go back to what they were doing"),
];
/// What the next click on the plan sets: a queue's service point or line point, a place, a trigger, a step's point.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Service(usize),
    Line(usize),
    Place(String),
    Trigger(usize),
    Step(usize, usize),
}
/// Apply a point picked on the plan.
pub fn apply_pick(app: &mut App, pick: Pick, w: [f64; 2]) {
    let before = app.model.clone();
    let fid = app.model.floors[app.floor].id.clone();
    let (x, y) = (
        (w[0] * 100.0).round() / 100.0,
        (w[1] * 100.0).round() / 100.0,
    );
    let ex = &mut app.model.extra;
    match pick {
        Pick::Service(k) => {
            if let Some(q) = arr_mut(ex, "queues")
                .get_mut(k)
                .and_then(|v| v.as_object_mut())
            {
                let s = arr_mut(q, "services")
                    .last()
                    .and_then(|v| f_of(v, "s"))
                    .unwrap_or(10.0);
                arr_mut(q, "services").push(json!({ "x": x, "y": y, "s": s }));
                q.insert("floor".into(), json!(fid));
            }
        }
        Pick::Line(k) => {
            if let Some(q) = arr_mut(ex, "queues")
                .get_mut(k)
                .and_then(|v| v.as_object_mut())
            {
                arr_mut(q, "path").push(json!([x, y]));
                q.insert("floor".into(), json!(fid));
            }
        }
        Pick::Place(set) => {
            let n = arr_mut(ex, "places").len();
            arr_mut(ex, "places")
                .push(json!({ "id": format!("pl{n}"), "floor": fid, "x": x, "y": y, "set": set }));
        }
        Pick::Trigger(k) => {
            if let Some(t) = arr_mut(ex, "triggers")
                .get_mut(k)
                .and_then(|v| v.as_object_mut())
            {
                t.insert("x".into(), json!(x));
                t.insert("y".into(), json!(y));
                t.insert("floor".into(), json!(fid));
            }
        }
        Pick::Step(b, q) => {
            if let Some(st) = arr_mut(ex, "behaviours")
                .get_mut(b)
                .and_then(|v| v.as_object_mut())
                .and_then(|bo| arr_mut(bo, "steps").get_mut(q))
                .and_then(|v| v.as_object_mut())
            {
                st.insert("x".into(), json!(x));
                st.insert("y".into(), json!(y));
                st.insert("floor".into(), json!(fid));
            }
        }
    }
    app.undo.push(before);
    app.redo.clear();
    app.result = None;
    app.agents = None;
}
fn xy_fields(ui: &mut egui::Ui, o: &mut Map<String, Value>) -> bool {
    let mut ch = false;
    for k in ["x", "y"] {
        let mut v = o.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
        if ui
            .add(
                egui::DragValue::new(&mut v)
                    .speed(0.05)
                    .prefix(format!("{k} "))
                    .suffix(" m"),
            )
            .changed()
        {
            o.insert(k.into(), json!((v * 100.0).round() / 100.0));
            ch = true;
        }
    }
    ch
}
/// Which profiles may pass a door ("accept": the allowed profile ids; absent = everyone).
pub fn accept(
    ui: &mut egui::Ui,
    extra: &mut Map<String, Value>,
    profs: &[(String, String)],
) -> bool {
    let mut ch = false;
    ui.separator();
    ui.label(RichText::new("Who may use it").strong());
    let limited = extra.get("accept").is_some_and(|v| v.is_array());
    let mut set: Vec<String> = match extra.get("accept").and_then(|v| v.as_array()) {
        Some(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        None => profs.iter().map(|p| p.0.clone()).collect(),
    };
    ui.horizontal_wrapped(|ui| {
        for p in profs {
            let mut on = set.contains(&p.0);
            if ui.checkbox(&mut on, &p.1).changed() {
                if on {
                    set.push(p.0.clone());
                } else {
                    set.retain(|x| x != &p.0);
                }
                ch = true;
            }
        }
    });
    if ch {
        if profs.iter().all(|p| set.contains(&p.0)) {
            extra.remove("accept");
        } else {
            let keep: Vec<&String> = profs
                .iter()
                .map(|p| &p.0)
                .filter(|id| set.contains(id))
                .collect();
            extra.insert("accept".into(), json!(keep));
        }
    } else if limited {
        ui.label(
            RichText::new(if set.is_empty() {
                "Nobody may use this door."
            } else {
                "Other profiles plan their routes without this door."
            })
            .weak(),
        );
    }
    ch
}
/// The timetable of a door or an exit: times at which it shuts, opens or becomes one way.
pub fn sched(ui: &mut egui::Ui, extra: &mut Map<String, Value>, is_exit: bool) -> bool {
    let mut ch = false;
    ui.separator();
    ui.label(RichText::new("Opens and closes").strong());
    let states: Vec<(String, String)> = [
        ("open", "Open"),
        ("closed", "Closed"),
        ("fwd", "One way"),
        ("rev", "One way, reversed"),
    ]
    .iter()
    .filter(|s| !is_exit || s.0 == "open" || s.0 == "closed")
    .map(|s| (s.0.to_string(), s.1.to_string()))
    .collect();
    let list = arr_mut(extra, "sched");
    let mut del = None;
    for (k, q) in list.iter_mut().enumerate() {
        let Some(a) = q.as_array_mut() else { continue };
        if a.len() < 2 {
            continue;
        }
        ui.horizontal(|ui| {
            let mut t = a[0].as_f64().unwrap_or(0.0);
            if ui
                .add(
                    egui::DragValue::new(&mut t)
                        .range(0.0..=86400.0)
                        .prefix("from ")
                        .suffix(" s"),
                )
                .changed()
            {
                a[0] = json!(t);
                ch = true;
            }
            let cur = a[1].as_str().unwrap_or("open").to_string();
            if let Some(v) = combo(ui, ("sch", k), &cur, &states) {
                a[1] = json!(v);
                ch = true;
            }
            if ui.small_button("×").clicked() {
                del = Some(k);
            }
        });
    }
    if let Some(k) = del {
        list.remove(k);
        ch = true;
    }
    if ui.button("Add a time").clicked() {
        let (t, st) = match list.last().and_then(|v| v.as_array()) {
            Some(a) => (
                a[0].as_f64().unwrap_or(0.0) + 60.0,
                if a[1].as_str() == Some("closed") {
                    "open"
                } else {
                    "closed"
                },
            ),
            None => (0.0, "closed"),
        };
        list.push(json!([t, st]));
        ch = true;
    }
    if ch {
        list.sort_by(|a, b| {
            let f = |v: &Value| {
                v.as_array()
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0)
            };
            f(a).partial_cmp(&f(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let empty = list.is_empty();
    if empty {
        extra.remove("sched");
    }
    ui.label(RichText::new(if empty { "Open all the time. Add times to shut or open it during the run." } else { "Before the first time it is open. People plan their route knowing which doors are shut." }).weak());
    ch
}
const WARN: Color32 = Color32::from_rgb(180, 90, 20);

// ------------------------------------------------------------------ JSON helpers --
fn s_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}
fn f_of(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}
fn arr_mut<'a>(m: &'a mut Map<String, Value>, k: &str) -> &'a mut Vec<Value> {
    if !m.get(k).is_some_and(|v| v.is_array()) {
        m.insert(k.into(), Value::Array(vec![]));
    }
    m.get_mut(k).unwrap().as_array_mut().unwrap()
}
fn obj_mut<'a>(m: &'a mut Map<String, Value>, k: &str) -> &'a mut Map<String, Value> {
    if !m.get(k).is_some_and(|v| v.is_object()) {
        m.insert(k.into(), Value::Object(Map::new()));
    }
    m.get_mut(k).unwrap().as_object_mut().unwrap()
}
fn set_opt(m: &mut Map<String, Value>, k: &str, v: Option<Value>) {
    match v {
        Some(v) => {
            m.insert(k.into(), v);
        }
        None => {
            m.remove(k);
        }
    }
}
/// A number field that can be empty; returns true when changed.
fn num_field(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    lo: f64,
    hi: f64,
    speed: f64,
    suffix: &str,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::DragValue::new(v)
                .range(lo..=hi)
                .speed(speed)
                .suffix(suffix),
        )
        .changed()
    })
    .inner
}
fn combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    cur: &str,
    opts: &[(String, String)],
) -> Option<String> {
    let mut out = None;
    let shown = opts
        .iter()
        .find(|o| o.0 == cur)
        .map(|o| o.1.clone())
        .unwrap_or_else(|| "—".into());
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(220.0)
        .show_ui(ui, |ui| {
            for (k, lab) in opts {
                if ui.selectable_label(k == cur, lab).clicked() {
                    out = Some(k.clone());
                }
            }
        });
    out
}

// ------------------------------------------------------------------ repeated runs --
pub struct RepRow {
    pub name: String,
    pub times: Vec<f64>,
    pub avg: Vec<f64>,
    pub fed: Vec<f64>,
    pub stalled: usize,
    /// runs of a stadium that could not start people at their seats, and the words that go with their times
    pub unseated: usize,
    pub caution: Option<&'static str>,
    pub err: Option<String>,
}
pub struct Repeats {
    pub n: usize,
    pub picks: Vec<String>,
    queue: Vec<(String, String, u32)>,
    cur: Option<(String, String, u32, Sim)>,
    model: Option<Model>,
    pub rows: Vec<RepRow>,
    pub busy: bool,
    pub stop: bool,
    pub status: String,
}
impl Default for Repeats {
    fn default() -> Self {
        Repeats {
            n: 10,
            picks: vec![String::new()],
            queue: vec![],
            cur: None,
            model: None,
            rows: vec![],
            busy: false,
            stop: false,
            status: String::new(),
        }
    }
}
impl Repeats {
    fn begin(&mut self, m: &Model) {
        let names = scenario_names(m);
        self.queue.clear();
        self.rows.clear();
        for id in &self.picks {
            let Some(name) = names.iter().find(|x| &x.0 == id).map(|x| x.1.clone()) else {
                continue;
            };
            self.rows.push(RepRow {
                name: name.clone(),
                times: vec![],
                avg: vec![],
                fed: vec![],
                stalled: 0,
                unseated: 0,
                caution: None,
                err: None,
            });
            for seed in 1..=self.n as u32 {
                self.queue.push((id.clone(), name.clone(), seed));
            }
        }
        self.queue.reverse();
        self.model = Some(m.clone());
        self.busy = !self.queue.is_empty();
        self.stop = false;
        self.status = String::new();
    }
    /// Runs a slice of the current run; returns true while there is more to do.
    pub fn tick(&mut self) -> bool {
        if !self.busy {
            return false;
        }
        if self.stop {
            self.busy = false;
            self.queue.clear();
            self.cur = None;
            self.status = "Stopped.".into();
            return false;
        }
        if self.cur.is_none() {
            let Some((id, name, seed)) = self.queue.pop() else {
                self.busy = false;
                self.status = "Done.".into();
                return false;
            };
            let mut m = self.model.clone().unwrap();
            m.extra
                .insert("activeScenario".into(), Value::from(id.clone()));
            m.params.extra.insert("seed".into(), Value::from(seed));
            // the same start as a single run: a stadium from its seats, where that can be done
            match es_engines::seated::start(&m).map(|r| r.0) {
                Ok(sim) => self.cur = Some((id, name, seed, sim)),
                Err(e) => {
                    if let Some(r) = self.rows.iter_mut().find(|r| r.name == name) {
                        r.err = Some(e);
                    }
                    self.queue.retain(|q| q.1 != name);
                }
            }
            return true;
        }
        let (_, name, seed, sim) = self.cur.as_mut().unwrap();
        let budget = if sim.g.sfpe { 300_000 } else { 40_000 };
        let steps = (budget / sim.n.max(1)).clamp(1, 400);
        for _ in 0..steps {
            if sim.done || sim.t >= 7200.0 {
                break;
            }
            sim.step(0.05);
        }
        self.status = format!("{name}: run {seed} of {} at {:.0} s", self.n, sim.t);
        if sim.done || sim.t >= 7200.0 {
            let s = sim.summary();
            let stalled = sim.stalled || !sim.done;
            if let Some(r) = self.rows.iter_mut().find(|r| &r.name == name) {
                r.times.push(s.time);
                r.avg.push(s.avg_time);
                if let Some(f) = s.fed_max {
                    r.fed.push(f);
                }
                if stalled {
                    r.stalled += 1;
                }
                if let Some(c) = es_engines::seated::caution(sim) {
                    r.unseated += 1;
                    r.caution = Some(c);
                }
            }
            self.cur = None;
        }
        true
    }
}
fn scenario_names(m: &Model) -> Vec<(String, String)> {
    let mut v = vec![(String::new(), "As drawn".to_string())];
    if let Some(a) = m.extra.get("scenarios").and_then(|x| x.as_array()) {
        for q in a {
            v.push((s_of(q, "id").to_string(), s_of(q, "name").to_string()));
        }
    }
    v
}
fn mean(a: &[f64]) -> f64 {
    if a.is_empty() {
        0.0
    } else {
        a.iter().sum::<f64>() / a.len() as f64
    }
}
fn sd(a: &[f64]) -> f64 {
    if a.len() < 2 {
        return 0.0;
    }
    let m = mean(a);
    (a.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / (a.len() - 1) as f64).sqrt()
}
fn pct(a: &[f64], p: f64) -> f64 {
    let mut b = a.to_vec();
    b.sort_by(|x, y| x.partial_cmp(y).unwrap());
    if b.is_empty() {
        return 0.0;
    }
    let k = ((p * b.len() as f64).ceil() as usize).clamp(1, b.len()) - 1;
    b[k]
}

// ------------------------------------------------------------------ FDS import --
/// Reads &DEVC lines from an FDS input file: (ID, quantity code, x, y, z).
pub fn parse_fds(text: &str) -> Vec<(String, &'static str, f64, f64, f64)> {
    let mut out = vec![];
    let up = text.to_uppercase();
    let mut from = 0;
    while let Some(k) = up[from..].find("&DEVC") {
        let st = from + k + 5;
        let Some(e) = text[st..].find('/') else { break };
        let block = &text[st..st + e];
        from = st + e + 1;
        let get = |key: &str| -> String {
            let bu = block.to_uppercase();
            let mut i0 = 0;
            while let Some(p) = bu[i0..].find(key) {
                let p = i0 + p;
                let before_ok = p == 0
                    || !bu.as_bytes()[p - 1].is_ascii_alphanumeric()
                        && bu.as_bytes()[p - 1] != b'_';
                let rest = &block[p + key.len()..];
                let rt = rest.trim_start();
                if before_ok && rt.starts_with('=') {
                    let v = rt[1..].trim_start();
                    if let Some(v) = v.strip_prefix('\'') {
                        return v.split('\'').next().unwrap_or("").trim().to_string();
                    }
                    return v.to_string();
                }
                i0 = p + key.len();
            }
            String::new()
        };
        let xyz = get("XYZ");
        let nums: Vec<f64> = xyz
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .take(3)
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() < 3 {
            continue;
        }
        let q = get("QUANTITY").to_uppercase();
        let sp = get("SPEC_ID").to_uppercase();
        let code = match (q.as_str(), sp.as_str()) {
            ("VISIBILITY", _) => "vis",
            ("VOLUME FRACTION", "CARBON MONOXIDE") => "co",
            ("VOLUME FRACTION", "CARBON DIOXIDE") => "co2",
            ("VOLUME FRACTION", "OXYGEN") => "o2",
            _ => continue,
        };
        out.push((get("ID"), code, nums[0], nums[1], nums[2]));
    }
    out
}
/// Reads an FDS _devc.csv: units row, ID row, then one row per output time.
pub fn parse_devc(text: &str) -> Result<(Vec<String>, Vec<String>, Vec<Vec<f64>>), String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() < 4 {
        return Err("That _devc.csv has no data rows.".into());
    }
    let split = |l: &str| -> Vec<String> {
        l.split(',')
            .map(|c| c.trim().trim_matches('"').trim().to_string())
            .collect()
    };
    let units = split(lines[0]);
    let ids = split(lines[1]);
    let mut cols: Vec<Vec<f64>> = vec![vec![]; ids.len()];
    for l in &lines[2..] {
        let c = split(l);
        if c.len() < ids.len() || c[0].parse::<f64>().is_err() {
            continue;
        }
        for (j, v) in c.iter().enumerate().take(ids.len()) {
            cols[j].push(v.parse().unwrap_or(0.0));
        }
    }
    Ok((units, ids, cols))
}
/// Builds the project's smoke block from the two files (same keys as the web app). Keeps offsets and settings.
pub fn smoke_from_files(
    m: &mut Model,
    fds_name: &str,
    fds: &str,
    csv: &str,
) -> Result<usize, String> {
    let dev = parse_fds(fds);
    let (units, ids, cols) = parse_devc(csv)?;
    let old = m.extra.get("smoke").cloned().unwrap_or(Value::Null);
    let mut used = vec![];
    let mut vals = Map::new();
    for (id, q, x, y, z) in dev {
        let Some(j) = ids.iter().position(|x| *x == id) else {
            continue;
        };
        if j < 1 {
            continue;
        }
        let u = units.get(j).map(|s| s.to_lowercase()).unwrap_or_default();
        if (q != "vis" && !u.contains("mol/mol")) || (q == "vis" && !u.is_empty() && u != "m") {
            continue;
        }
        vals.insert(id.clone(), json!(cols[j]));
        used.push(json!({ "id": id, "q": q, "x": x, "y": y, "z": z }));
    }
    if used.is_empty() {
        return Err(
            "No visibility or gas volume-fraction devices in that run matched the CSV columns."
                .into(),
        );
    }
    let n = used.len();
    let keep = |k: &str, d: Value| old.get(k).cloned().unwrap_or(d);
    m.extra.insert(
        "smoke".into(),
        json!({
            "name": fds_name, "on": true, "dev": used, "times": cols[0], "vals": vals,
            "dx": keep("dx", json!(0)), "dy": keep("dy", json!(0)), "dz": keep("dz", json!(0)),
            "slowOn": keep("slowOn", json!(false)), "v1": keep("v1", json!(3)), "v0": keep("v0", Value::Null), "vmin": keep("vmin", json!(0.2)),
            "fedOn": true, "o2lim": keep("o2lim", json!(19.5))
        }),
    );
    Ok(n)
}

// ------------------------------------------------------------------ the screens --
pub fn ui(app: &mut App, ui: &mut egui::Ui) {
    let before = app.model.clone();
    let mut changed = false;
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.heading("Set-up");
        ui.label(RichText::new("Profiles, behaviours, help to move, alarms, smoke and scenarios. Saved in the project with the same keys as the web app.").weak());
        changed |= profiles(app, ui);
        changed |= behaviours(app, ui);
        changed |= assist(app, ui);
        changed |= alarms(app, ui);
        changed |= drawings(app, ui);
        changed |= flow(app, ui);
        changed |= smoke(app, ui);
        changed |= scenarios(app, ui);
        repeats(app, ui);
    });
    if changed {
        app.undo.push(before);
        app.redo.clear();
        app.result = None;
        app.agents = None;
    }
}

fn profiles(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let behs: Vec<(String, String)> =
        std::iter::once((String::new(), "Evacuate (quickest exit)".to_string()))
            .chain(
                app.model
                    .extra
                    .get("behaviours")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .map(|b| (s_of(b, "id").to_string(), s_of(b, "name").to_string())),
            )
            .collect();
    egui::CollapsingHeader::new(RichText::new("Occupant profiles").strong())
        .id_salt("su_prof")
        .default_open(true)
        .show(ui, |ui| {
            let mut del = None;
            let np = app.model.profiles.len();
            for (k, p) in app.model.profiles.iter_mut().enumerate() {
                egui::CollapsingHeader::new(format!("{} · {:.2} m/s", p.name, p.speed))
                    .id_salt(("prof", k))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            ch |= ui.text_edit_singleline(&mut p.name).changed();
                        });
                        ch |= num_field(ui, "Walking speed", &mut p.speed, 0.1, 3.0, 0.01, " m/s");
                        // the figure this profile is drawn as in 3D (same key as the web app; visual only)
                        let auto = crate::figures::kind_of(&es_core::Profile { extra: Default::default(), ..p.clone() });
                        let own = s_of(&Value::Object(p.extra.clone()), "figure").to_string();
                        let mut figs: Vec<(String, String)> = crate::figures::kinds().into_iter().filter(|k| k.0 != "custom" || own == "custom").collect();
                        let auto_name = figs.iter().find(|k| k.0 == auto).map(|k| k.1.clone()).unwrap_or_default();
                        figs.insert(0, (String::new(), format!("From the name ({auto_name})")));
                        ui.horizontal(|ui| {
                            ui.label("3D figure");
                            if let Some(v) = combo(ui, ("fig", k), &own, &figs) {
                                set_opt(&mut p.extra, "figure", if v.is_empty() { None } else { Some(json!(v)) });
                                ch = true;
                            }
                        });
                        if own == "custom" {
                            ui.label(RichText::new("Imported model: this app does not read imported models yet and draws an adult. The model stays in the project.").weak());
                        }
                        let e = &mut p.extra;
                        let logn = s_of(&Value::Object(e.clone()), "preDist") == "lognormal";
                        let mut kind = if logn {
                            "lognormal".to_string()
                        } else {
                            "uniform".to_string()
                        };
                        ui.horizontal(|ui| {
                            ui.label("Pre-movement");
                            if let Some(v) = combo(
                                ui,
                                ("pd", k),
                                &kind,
                                &[
                                    ("uniform".into(), "Flat range (from–to)".into()),
                                    ("lognormal".into(), "Lognormal (mean, SD)".into()),
                                ],
                            ) {
                                kind = v;
                                set_opt(
                                    e,
                                    "preDist",
                                    if kind == "lognormal" {
                                        Some(json!("lognormal"))
                                    } else {
                                        None
                                    },
                                );
                                ch = true;
                            }
                        });
                        if kind == "lognormal" {
                            let mut mm = e.get("preMean").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            let mut s2 = e.get("preSd").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            if num_field(ui, "Mean", &mut mm, 0.0, 36000.0, 1.0, " s") {
                                set_opt(
                                    e,
                                    "preMean",
                                    if mm > 0.0 { Some(json!(mm)) } else { None },
                                );
                                ch = true;
                            }
                            if num_field(ui, "Standard deviation", &mut s2, 0.0, 36000.0, 1.0, " s")
                            {
                                set_opt(e, "preSd", if s2 > 0.0 { Some(json!(s2)) } else { None });
                                ch = true;
                            }
                            if mm <= 0.0 {
                                ui.colored_label(WARN, "Give a mean, or the flat range is used.");
                            }
                        } else {
                            let mut a = e.get("preMin").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            let mut b = e.get("preMax").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            if num_field(ui, "From", &mut a, 0.0, 36000.0, 1.0, " s") {
                                e.insert("preMin".into(), json!(a));
                                ch = true;
                            }
                            if num_field(ui, "To", &mut b, 0.0, 36000.0, 1.0, " s") {
                                e.insert("preMax".into(), json!(b));
                                ch = true;
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.label("Behaviour");
                            let cur = e
                                .get("behaviour")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if let Some(v) = combo(ui, ("pb", k), &cur, &behs) {
                                set_opt(
                                    e,
                                    "behaviour",
                                    if v.is_empty() { None } else { Some(json!(v)) },
                                );
                                ch = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Help to move");
                            let cur = e
                                .get("assist")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if let Some(v) = combo(
                                ui,
                                ("pa", k),
                                &cur,
                                &[
                                    ("".into(), "Moves on their own".into()),
                                    ("needs".into(), "Needs help to move".into()),
                                    ("gives".into(), "Gives help (staff)".into()),
                                ],
                            ) {
                                set_opt(
                                    e,
                                    "assist",
                                    if v.is_empty() { None } else { Some(json!(v)) },
                                );
                                ch = true;
                            }
                        });
                        if e.get("assist").and_then(|v| v.as_str()) == Some("needs") {
                            let mut v =
                                e.get("assistSpeed").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            if num_field(
                                ui,
                                "Speed while being helped (0 = own)",
                                &mut v,
                                0.0,
                                3.0,
                                0.01,
                                " m/s",
                            ) {
                                set_opt(
                                    e,
                                    "assistSpeed",
                                    if v > 0.0 { Some(json!(v)) } else { None },
                                );
                                ch = true;
                            }
                        }
                        let mut g = e.get("group").and_then(|v| v.as_f64()).unwrap_or(1.0);
                        if num_field(ui, "Moves in groups of", &mut g, 1.0, 12.0, 0.1, "") {
                            let g = g.round();
                            set_opt(
                                e,
                                "group",
                                if g > 1.0 { Some(json!(g as i64)) } else { None },
                            );
                            ch = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("Stairs");
                            let cur = e
                                .get("stairs")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if let Some(v) = combo(
                                ui,
                                ("ps", k),
                                &cur,
                                &[
                                    ("".into(), "Uses stairs".into()),
                                    ("none".into(), "Cannot use stairs".into()),
                                ],
                            ) {
                                set_opt(
                                    e,
                                    "stairs",
                                    if v.is_empty() { None } else { Some(json!(v)) },
                                );
                                ch = true;
                            }
                        });
                        if np > 1 && ui.button("Delete profile").clicked() {
                            del = Some(k);
                        }
                    });
            }
            if let Some(k) = del {
                let id = app.model.profiles[k].id.clone();
                app.model.profiles.remove(k);
                let first = app.model.profiles[0].id.clone();
                for r in app.model.rooms.iter_mut() {
                    if r.extra.get("profile").and_then(|v| v.as_str()) == Some(&id) {
                        r.extra.insert("profile".into(), json!(first));
                    }
                }
                ch = true;
            }
            if ui.button("New profile (copy of the first)").clicked() {
                let mut p = app.model.profiles[0].clone();
                p.id = format!(
                    "p{}",
                    app.model.profiles.len() + 1 + (app.model.rooms.len() * 7)
                );
                while app.model.profiles.iter().any(|q| q.id == p.id) {
                    p.id.push('x');
                }
                p.name = format!("Profile {}", app.model.profiles.len() + 1);
                app.model.profiles.push(p);
                ch = true;
            }
        });
    ch
}

fn behaviours(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let rooms: Vec<(String, String)> = std::iter::once((String::new(), "Pick a room…".to_string()))
        .chain(
            app.model
                .rooms
                .iter()
                .map(|r| (r.id.clone(), r.name.clone())),
        )
        .collect();
    let exits: Vec<(String, String)> = app
        .model
        .exits
        .iter()
        .map(|e| (e.id.clone(), e.name.clone()))
        .collect();
    let users: Vec<(String, String)> = app
        .model
        .profiles
        .iter()
        .map(|p| {
            (
                p.extra
                    .get("behaviour")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                p.name.clone(),
            )
        })
        .collect();
    let mut new_id = 0;
    let floors: Vec<(String, String)> = app
        .model
        .floors
        .iter()
        .map(|f| (f.id.clone(), f.name.clone()))
        .collect();
    let profs: Vec<(String, String)> =
        std::iter::once((String::new(), "Pick a profile…".to_string()))
            .chain(
                app.model
                    .profiles
                    .iter()
                    .map(|p| (p.id.clone(), p.name.clone())),
            )
            .collect();
    let queues: Vec<(String, String)> = app
        .model
        .extra
        .get("queues")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|q| (s_of(q, "id").to_string(), s_of(q, "name").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let behs: Vec<(String, String)> =
        std::iter::once((String::new(), "Pick a behaviour…".to_string()))
            .chain(
                app.model
                    .extra
                    .get("behaviours")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|q| (s_of(q, "id").to_string(), s_of(q, "name").to_string()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            )
            .collect();
    let mut sets: Vec<(String, String)> = vec![(String::new(), "Any place".to_string())];
    if let Some(a) = app.model.extra.get("places").and_then(|v| v.as_array()) {
        for p in a {
            let s = s_of(p, "set");
            if !s.is_empty() && !sets.iter().any(|q| q.0 == s) {
                sets.push((s.to_string(), format!("Set {s}")));
            }
        }
    }
    let cur_floor = app.model.floors[app.floor].id.clone();
    let mut want_pick: Option<Pick> = None;
    egui::CollapsingHeader::new(RichText::new("Behaviours").strong()).id_salt("su_beh").show(ui, |ui| {
        ui.label(RichText::new("Steps each person with that profile follows in order after their pre-movement time. Without \"stay\" or \"leave\" at the end, people then head for the quickest exit.").weak());
        let list = arr_mut(&mut app.model.extra, "behaviours");
        let mut del = None;
        for (bi, b) in list.iter_mut().enumerate() {
            let Some(bo) = b.as_object_mut() else { continue };
            let id = bo.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let mut name = bo.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if ui.text_edit_singleline(&mut name).changed() {
                        bo.insert("name".into(), json!(name));
                        ch = true;
                    }
                    if ui.button("×").on_hover_text("Delete this behaviour").clicked() {
                        del = Some((bi, id.clone()));
                    }
                });
                let steps = arr_mut(bo, "steps");
                let mut act: Option<(usize, i32)> = None;
                for (qi, q) in steps.iter_mut().enumerate() {
                    let Some(qo) = q.as_object_mut() else { continue };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{}.", qi + 1));
                        let t = qo.get("t").and_then(|v| v.as_str()).unwrap_or("exit").to_string();
                        let kinds: Vec<(String, String)> = STEP_KINDS.iter().map(|k| (k.0.into(), k.1.into())).collect();
                        if let Some(v) = combo(ui, ("sk", bi, qi), &t, &kinds) {
                            qo.insert("t".into(), json!(v));
                            if v == "wait" && !qo.get("s").and_then(|x| x.as_f64()).is_some_and(|x| x > 0.0) {
                                qo.insert("s".into(), json!(30));
                            }
                            match v.as_str() {
                                "point" => {
                                    qo.entry("floor").or_insert(json!(cur_floor));
                                    qo.entry("x").or_insert(json!(0.0));
                                    qo.entry("y").or_insert(json!(0.0));
                                    qo.entry("r").or_insert(json!(0.5));
                                }
                                "until" => {
                                    qo.entry("s").or_insert(json!(60));
                                }
                                "queue" => {
                                    qo.entry("queues").or_insert(json!(queues.first().map(|q| vec![q.0.clone()]).unwrap_or_default()));
                                }
                                "seat" => {
                                    qo.entry("set").or_insert(json!(""));
                                }
                                "speed" => {
                                    qo.entry("mode").or_insert(json!("x"));
                                    qo.entry("val").or_insert(json!(0.5));
                                }
                                _ => {}
                            }
                            ch = true;
                        }
                        match t.as_str() {
                            "point" => {
                                let cur = qo.get("floor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                if let Some(v) = combo(ui, ("spf", bi, qi), &cur, &floors) {
                                    qo.insert("floor".into(), json!(v));
                                    ch = true;
                                }
                                ch |= xy_fields(ui, qo);
                                let mut r = qo.get("r").and_then(|v| v.as_f64()).unwrap_or(0.5);
                                if ui.add(egui::DragValue::new(&mut r).range(0.2..=50.0).speed(0.05).prefix("within ").suffix(" m")).changed() {
                                    qo.insert("r".into(), json!(r));
                                    ch = true;
                                }
                                if ui.small_button("Pick on the plan").clicked() {
                                    want_pick = Some(Pick::Step(bi, qi));
                                }
                            }
                            "until" => {
                                let mut s = qo.get("s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                if ui.add(egui::DragValue::new(&mut s).range(0.0..=86400.0).suffix(" s after the start")).changed() {
                                    qo.insert("s".into(), json!(s));
                                    ch = true;
                                }
                            }
                            "queue" => {
                                let mut set: Vec<String> = qo.get("queues").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                                let mut c2 = false;
                                if queues.is_empty() {
                                    ui.label(RichText::new("No queue yet: add one under Queues, places & triggers.").weak());
                                }
                                for (qid, qn) in &queues {
                                    let mut on = set.contains(qid);
                                    if ui.checkbox(&mut on, qn).changed() {
                                        if on {
                                            set.push(qid.clone());
                                        } else {
                                            set.retain(|x| x != qid);
                                        }
                                        c2 = true;
                                    }
                                }
                                if c2 {
                                    qo.insert("queues".into(), json!(set));
                                    ch = true;
                                }
                            }
                            "seat" => {
                                let cur = qo.get("set").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                if let Some(v) = combo(ui, ("sst", bi, qi), &cur, &sets) {
                                    qo.insert("set".into(), json!(v));
                                    ch = true;
                                }
                            }
                            "behaviour" | "profile" => {
                                let cur = qo.get("to").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                let opts: Vec<(String, String)> = if t == "behaviour" { behs.iter().filter(|b| b.0 != id).cloned().collect() } else { profs.clone() };
                                if let Some(v) = combo(ui, ("sto", bi, qi), &cur, &opts) {
                                    qo.insert("to".into(), json!(v));
                                    ch = true;
                                }
                            }
                            "speed" => {
                                let mut val = qo.get("val").and_then(|v| v.as_f64()).unwrap_or(1.0);
                                if ui.add(egui::DragValue::new(&mut val).range(0.05..=10.0).speed(0.01)).changed() {
                                    qo.insert("val".into(), json!(val));
                                    ch = true;
                                }
                                let cur = qo.get("mode").and_then(|v| v.as_str()).unwrap_or("x").to_string();
                                if let Some(v) = combo(ui, ("ssm", bi, qi), &cur, &[("x".into(), "times their own speed".into()), ("v".into(), "m/s".into())]) {
                                    qo.insert("mode".into(), json!(v));
                                    ch = true;
                                }
                            }
                            "wait" => {
                                let mut s = qo.get("s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                if ui.add(egui::DragValue::new(&mut s).range(0.0..=36000.0).suffix(" s")).changed() {
                                    qo.insert("s".into(), json!(s));
                                    ch = true;
                                }
                            }
                            "room" => {
                                let cur = qo.get("room").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                if let Some(v) = combo(ui, ("sr", bi, qi), &cur, &rooms) {
                                    set_opt(qo, "room", if v.is_empty() { None } else { Some(json!(v)) });
                                    ch = true;
                                }
                            }
                            "exits" => {
                                let mut set: Vec<String> = qo.get("exits").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                                let mut c2 = false;
                                for (eid, en) in &exits {
                                    let mut on = set.contains(eid);
                                    if ui.checkbox(&mut on, en).changed() {
                                        if on {
                                            set.push(eid.clone());
                                        } else {
                                            set.retain(|x| x != eid);
                                        }
                                        c2 = true;
                                    }
                                }
                                if c2 {
                                    qo.insert("exits".into(), json!(set));
                                    ch = true;
                                }
                            }
                            _ => {}
                        }
                        if ui.small_button("Up").on_hover_text("Move this step up").clicked() {
                            act = Some((qi, -1));
                        }
                        if ui.small_button("Down").on_hover_text("Move this step down").clicked() {
                            act = Some((qi, 1));
                        }
                        if ui.small_button("×").clicked() {
                            act = Some((qi, 0));
                        }
                    });
                }
                if let Some((qi, d)) = act {
                    if d == 0 {
                        steps.remove(qi);
                    } else {
                        let j = qi as i32 + d;
                        if j >= 0 && (j as usize) < steps.len() {
                            steps.swap(qi, j as usize);
                        }
                    }
                    ch = true;
                }
                ui.horizontal(|ui| {
                    let kinds: Vec<(String, String)> = std::iter::once((String::new(), "Add a step…".to_string())).chain(STEP_KINDS.iter().map(|k| (k.0.to_string(), k.1.to_string()))).collect();
                    if let Some(k) = combo(ui, ("addstep", bi), "", &kinds) {
                        if !k.is_empty() {
                            steps.push(match k.as_str() {
                                "wait" => json!({ "t": k, "s": 30 }),
                                "point" => json!({ "t": k, "floor": cur_floor, "x": 0.0, "y": 0.0, "r": 0.5 }),
                                "until" => json!({ "t": k, "s": 60 }),
                                "queue" => json!({ "t": k, "queues": queues.first().map(|q| vec![q.0.clone()]).unwrap_or_default() }),
                                "seat" => json!({ "t": k, "set": "" }),
                                "speed" => json!({ "t": k, "mode": "x", "val": 0.5 }),
                                _ => json!({ "t": k }),
                            });
                            ch = true;
                        }
                    }
                });
                let who: Vec<&str> = users.iter().filter(|u| u.0 == id).map(|u| u.1.as_str()).collect();
                ui.label(RichText::new(if who.is_empty() { "No profile uses it yet (set it on the profile).".to_string() } else { format!("Used by: {}.", who.join(", ")) }).weak());
            });
            new_id = new_id.max(bi + 1);
        }
        if let Some((k, _)) = &del {
            list.remove(*k);
            ch = true;
        }
        if ui.button("New behaviour").clicked() {
            let n = list.len() + 1;
            let mut id = format!("b{n}");
            while list.iter().any(|b| s_of(b, "id") == id) {
                id.push('x');
            }
            list.push(json!({ "id": id, "name": format!("Behaviour {n}"), "steps": [{ "t": "wait", "s": 30 }, { "t": "exit" }] }));
            ch = true;
        }
        if let Some((_, id)) = del {
            for p in app.model.profiles.iter_mut() {
                if p.extra.get("behaviour").and_then(|v| v.as_str()) == Some(&id) {
                    p.extra.remove("behaviour");
                }
            }
        }
    });
    if want_pick.is_some() {
        app.pick = want_pick;
    }
    ch
}

/// Place a DXF drawing on the current floor, in the web app's format ("drawings" on the floor).
pub fn import_dxf(app: &mut App, text: &str, name: &str) -> String {
    let p = es_core::dxf::parse(text);
    if p.paths.is_empty() {
        return format!("No lines, polylines, arcs or blocks found in {name}.");
    }
    let k = if p.unit.is_some() {
        1.0
    } else {
        es_core::dxf::guess_unit(p.bbox)
    };
    let r4 = |v: f64| (v * 10000.0).round() / 10000.0;
    let paths: Vec<Value> = p
        .paths
        .iter()
        .take(80000)
        .map(|q| {
            let pts: Vec<Value> = q
                .pts
                .iter()
                .map(|v| {
                    json!([
                        r4((v[0] - p.bbox[0]) * k + 1.0),
                        r4((v[1] - p.bbox[1]) * k + 1.0)
                    ])
                })
                .collect();
            if q.block.is_empty() {
                json!({ "layer": q.layer, "closed": q.closed, "pts": pts })
            } else {
                json!({ "layer": q.layer, "closed": q.closed, "block": q.block, "pts": pts })
            }
        })
        .collect();
    let unit = p.unit.unwrap_or(k);
    let unit_name = if p.unit.is_some() {
        es_core::dxf::unit_name(unit).to_string()
    } else {
        format!("guessed: {}", es_core::dxf::unit_name(k))
    };
    let before = app.model.clone();
    let n = paths.len();
    let id = format!(
        "dxf{}",
        app.model
            .floors
            .iter()
            .map(|f| f
                .extra
                .get("drawings")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0))
            .sum::<usize>()
            + 1
    );
    let f = &mut app.model.floors[app.floor];
    arr_mut(&mut f.extra, "drawings").push(json!({ "id": id, "kind": "dxf", "name": name, "page": 1, "x": -1.0, "y": -1.0, "scale": 1, "opacity": 1, "tone": 0,
        "hidden": false, "w": 1, "h": 1, "ptsPerPx": 0, "pages": 1, "paths": paths, "k": 1, "unit": unit, "unitName": unit_name, "off": [] }));
    app.undo.push(before);
    app.redo.clear();
    app.cam.fitted = false;
    format!("{name}: {n} shapes on {} layers, units {unit_name}. Turn layers into rooms under Set-up > Drawings, or trace over it.", p.layers.len())
}
/// Drawings placed on the current floor: show or hide, layers, closed shapes into rooms.
fn drawings(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let fi = app.floor;
    if app.model.floors[fi]
        .extra
        .get("drawings")
        .and_then(|v| v.as_array())
        .is_none_or(|a| a.is_empty())
    {
        return false;
    }
    let fid = app.model.floors[fi].id.clone();
    let prof0 = app
        .model
        .profiles
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_default();
    let mut new_rooms: Vec<Vec<[f64; 2]>> = vec![];
    let mut new_obst: Vec<Vec<[f64; 2]>> = vec![];
    egui::CollapsingHeader::new(RichText::new("Drawings on this floor").strong()).id_salt("su_dw").show(ui, |ui| {
        let list = arr_mut(&mut app.model.floors[fi].extra, "drawings");
        let mut del = None;
        for (di, d) in list.iter_mut().enumerate() {
            let Some(o) = d.as_object_mut() else { continue };
            if o.get("kind").and_then(|v| v.as_str()) != Some("dxf") {
                ui.label(RichText::new(format!("{}: a PDF or picture placed in the web app. It is kept in the file but not drawn here.", o.get("name").and_then(|v| v.as_str()).unwrap_or("Drawing"))).weak());
                continue;
            }
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(o.get("name").and_then(|v| v.as_str()).unwrap_or("Drawing")).strong());
                    let mut hid = o.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
                    if ui.checkbox(&mut hid, "Hide").changed() {
                        o.insert("hidden".into(), json!(hid));
                        ch = true;
                    }
                    if ui.button("×").on_hover_text("Remove this drawing").clicked() {
                        del = Some(di);
                    }
                });
                ui.label(RichText::new(format!("Units: {}", o.get("unitName").and_then(|v| v.as_str()).unwrap_or("metres"))).weak());
                ui.horizontal(|ui| {
                    for (key, lab) in [("x", "Move x "), ("y", "y ")] {
                        let mut v = o.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0);
                        if ui.add(egui::DragValue::new(&mut v).speed(0.05).prefix(lab).suffix(" m")).changed() {
                            o.insert(key.into(), json!(v));
                            ch = true;
                        }
                    }
                });
                let mut layers: Vec<(String, usize, usize)> = vec![];
                for p in o.get("paths").and_then(|v| v.as_array()).into_iter().flatten() {
                    let l = p.get("layer").and_then(|v| v.as_str()).unwrap_or("0");
                    let closed = p.get("closed").and_then(|v| v.as_bool()).unwrap_or(false) as usize;
                    match layers.iter_mut().find(|q| q.0 == l) {
                        Some(q) => {
                            q.1 += 1;
                            q.2 += closed;
                        }
                        None => layers.push((l.to_string(), 1, closed)),
                    }
                }
                let mut off: Vec<String> = o.get("off").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                let (dx, dy, k) = (o.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0), o.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0), o.get("k").and_then(|v| v.as_f64()).unwrap_or(1.0));
                egui::Grid::new(("lay", di)).striped(true).num_columns(3).show(ui, |ui| {
                    for (l, n, closed) in &layers {
                        let mut on = !off.contains(l);
                        if ui.checkbox(&mut on, l).changed() {
                            if on {
                                off.retain(|x| x != l);
                            } else {
                                off.push(l.clone());
                            }
                            o.insert("off".into(), json!(off));
                            ch = true;
                        }
                        ui.label(format!("{n} shapes"));
                        if *closed > 0 {
                            if ui.small_button(format!("{closed} closed: make rooms")).on_hover_text("Closed shapes of 1 m² or more on this layer become rooms").clicked() {
                                for p in o.get("paths").and_then(|v| v.as_array()).into_iter().flatten() {
                                    if p.get("layer").and_then(|v| v.as_str()).unwrap_or("0") != l || p.get("closed").and_then(|v| v.as_bool()) != Some(true) {
                                        continue;
                                    }
                                    let pts: Vec<[f64; 2]> = p.get("pts").and_then(|v| v.as_array()).into_iter().flatten()
                                        .filter_map(|q| Some([dx + q.get(0)?.as_f64()? * k, dy + q.get(1)?.as_f64()? * k])).collect();
                                    if pts.len() >= 3 && es_core::dxf::area(&pts).abs() >= 1.0 {
                                        new_rooms.push(pts);
                                    }
                                }
                            }
                        if ui.small_button("obstructions").on_hover_text("Closed shapes on this layer (0.02 m² or more) become obstructions people walk around: furniture, columns, walls").clicked() {
                                for p in o.get("paths").and_then(|v| v.as_array()).into_iter().flatten() {
                                    if p.get("layer").and_then(|v| v.as_str()).unwrap_or("0") != l || p.get("closed").and_then(|v| v.as_bool()) != Some(true) {
                                        continue;
                                    }
                                    let pts: Vec<[f64; 2]> = p.get("pts").and_then(|v| v.as_array()).into_iter().flatten()
                                        .filter_map(|q| Some([dx + q.get(0)?.as_f64()? * k, dy + q.get(1)?.as_f64()? * k])).collect();
                                    if pts.len() >= 3 && es_core::dxf::area(&pts).abs() >= 0.02 {
                                        new_obst.push(pts);
                                    }
                                }
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            });
        }
        if let Some(k) = del {
            list.remove(k);
            ch = true;
        }
    });
    if !new_obst.is_empty() {
        for pts in new_obst {
            let n = app.model.obstacles.len() + 1;
            let mut id = format!("o{n}");
            while app.model.obstacles.iter().any(|r| r.id == id) {
                id.push('x');
            }
            app.model.obstacles.push(es_core::Obstacle {
                id,
                floor: fid.clone(),
                pts,
                kind: None,
                h: Some(1.0),
                extra: Map::new(),
            });
        }
        ch = true;
    }
    if !new_rooms.is_empty() {
        for pts in new_rooms {
            let n = app.model.rooms.len() + 1;
            let mut extra = Map::new();
            extra.insert("speedMod".into(), 1.into());
            extra.insert("profile".into(), json!(prof0));
            let mut id = format!("r{n}");
            while app.model.rooms.iter().any(|r| r.id == id) {
                id.push('x');
            }
            app.model.rooms.push(es_core::Room {
                id,
                floor: fid.clone(),
                name: format!("Room {n}"),
                pts,
                usage: "Office".into(),
                factor: 10.0,
                extra,
                ..Default::default()
            });
        }
        ch = true;
    }
    ch
}

/// Queues, places and triggers.
fn flow(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let floors: Vec<(String, String)> = app
        .model
        .floors
        .iter()
        .map(|f| (f.id.clone(), f.name.clone()))
        .collect();
    let cur_floor = app.model.floors[app.floor].id.clone();
    let rooms: Vec<(String, String, String, Vec<[f64; 2]>)> = app
        .model
        .rooms
        .iter()
        .map(|r| (r.id.clone(), r.name.clone(), r.floor.clone(), r.pts.clone()))
        .collect();
    let profs: Vec<(String, String)> = app
        .model
        .profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let behs: Vec<(String, String)> =
        std::iter::once((String::new(), "Pick a behaviour…".to_string()))
            .chain(
                app.model
                    .extra
                    .get("behaviours")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|q| (s_of(q, "id").to_string(), s_of(q, "name").to_string()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            )
            .collect();
    let mut want_pick: Option<Pick> = None;
    egui::CollapsingHeader::new(RichText::new("Queues").strong()).id_salt("su_qu").show(ui, |ui| {
        ui.label(RichText::new("A queue has service points and a line. People sent to it by a behaviour step go to a free service point, stay for its service time, then carry on. When every point is busy they wait along the line, first come first served.").weak());
        let list = arr_mut(&mut app.model.extra, "queues");
        let mut del = None;
        for (qi, q) in list.iter_mut().enumerate() {
            let Some(qo) = q.as_object_mut() else { continue };
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let mut name = qo.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0)).changed() {
                        qo.insert("name".into(), json!(name));
                        ch = true;
                    }
                    let cur = qo.get("floor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(v) = combo(ui, ("qf", qi), &cur, &floors) {
                        qo.insert("floor".into(), json!(v));
                        ch = true;
                    }
                    if ui.button("×").on_hover_text("Delete this queue").clicked() {
                        del = Some(qi);
                    }
                });
                ui.label(RichText::new("Service points").strong());
                let sv = arr_mut(qo, "services");
                let mut d2 = None;
                for (si, s) in sv.iter_mut().enumerate() {
                    let Some(so) = s.as_object_mut() else { continue };
                    ui.horizontal(|ui| {
                        ch |= xy_fields(ui, so);
                        let mut t = so.get("s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        if ui.add(egui::DragValue::new(&mut t).range(0.0..=3600.0).prefix("service ").suffix(" s")).changed() {
                            so.insert("s".into(), json!(t));
                            ch = true;
                        }
                        if ui.small_button("×").clicked() {
                            d2 = Some(si);
                        }
                    });
                }
                if let Some(k) = d2 {
                    sv.remove(k);
                    ch = true;
                }
                let none = sv.is_empty();
                if ui.button("Add a service point on the plan").clicked() {
                    want_pick = Some(Pick::Service(qi));
                }
                ui.label(RichText::new("The line, front first").strong());
                let path = arr_mut(qo, "path");
                let mut d3 = None;
                for (pi, p) in path.iter_mut().enumerate() {
                    let Some(a) = p.as_array_mut() else { continue };
                    if a.len() < 2 {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.label(format!("{}.", pi + 1));
                        for (c, lab) in ["x ", "y "].iter().enumerate() {
                            let mut v = a[c].as_f64().unwrap_or(0.0);
                            if ui.add(egui::DragValue::new(&mut v).speed(0.05).prefix(*lab).suffix(" m")).changed() {
                                a[c] = json!((v * 100.0).round() / 100.0);
                                ch = true;
                            }
                        }
                        if ui.small_button("×").clicked() {
                            d3 = Some(pi);
                        }
                    });
                }
                if let Some(k) = d3 {
                    path.remove(k);
                    ch = true;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Add a point of the line on the plan").clicked() {
                        want_pick = Some(Pick::Line(qi));
                    }
                    let mut sp = qo.get("spacing").and_then(|v| v.as_f64()).unwrap_or(0.6);
                    if ui.add(egui::DragValue::new(&mut sp).range(0.3..=3.0).speed(0.01).prefix("space between people ").suffix(" m")).changed() {
                        qo.insert("spacing".into(), json!(sp));
                        ch = true;
                    }
                });
                if none {
                    ui.colored_label(WARN, "Add at least one service point, or nobody can use this queue.");
                }
            });
        }
        if let Some(k) = del {
            list.remove(k);
            ch = true;
        }
        if ui.button("New queue").clicked() {
            let n = list.len() + 1;
            let mut id = format!("q{n}");
            while list.iter().any(|b| s_of(b, "id") == id) {
                id.push('x');
            }
            list.push(json!({ "id": id, "name": format!("Queue {n}"), "floor": cur_floor, "path": [], "services": [], "spacing": 0.6 }));
            ch = true;
        }
    });
    egui::CollapsingHeader::new(RichText::new("Places").strong()).id_salt("su_pl").show(ui, |ui| {
        ui.label(RichText::new("A place holds one person: a seat, a waiting spot, a refuge space. The step \"Go to a free place\" gives each person the nearest free one; they keep it until \"Give up the place\".").weak());
        let list = arr_mut(&mut app.model.extra, "places");
        let mut sets: Vec<(String, usize)> = vec![];
        for p in list.iter() {
            let s = s_of(p, "set").to_string();
            match sets.iter_mut().find(|q| q.0 == s) {
                Some(q) => q.1 += 1,
                None => sets.push((s, 1)),
            }
        }
        let mut drop_set: Option<String> = None;
        for (s, c) in &sets {
            ui.horizontal(|ui| {
                ui.label(format!("{}: {c} places", if s.is_empty() { "(no set)" } else { s.as_str() }));
                if ui.small_button("Remove these").clicked() {
                    drop_set = Some(s.clone());
                }
            });
        }
        if let Some(s) = drop_set {
            list.retain(|p| s_of(p, "set") != s);
            ch = true;
        }
        let prio = &mut app.place_prio;
        let g = &mut app.place_gen;
        ui.horizontal_wrapped(|ui| {
            ui.label("Fill");
            let shown = rooms.iter().find(|r| r.0 == g.0).map(|r| r.1.clone()).unwrap_or_else(|| "Pick a room…".into());
            egui::ComboBox::from_id_salt("plroom").selected_text(shown).width(150.0).show_ui(ui, |ui| {
                for r in &rooms {
                    if ui.selectable_label(r.0 == g.0, &r.1).clicked() {
                        g.0 = r.0.clone();
                    }
                }
            });
            ui.add(egui::DragValue::new(&mut g.1).range(0.3..=10.0).speed(0.01).prefix("every ").suffix(" m"));
            ui.add(egui::DragValue::new(&mut g.2).range(0.3..=10.0).speed(0.01).prefix("rows ").suffix(" m apart"));
            ui.label("set");
            ui.add(egui::TextEdit::singleline(&mut g.3).desired_width(50.0));
            ui.add(egui::DragValue::new(prio).range(-99..=99).prefix("priority ")).on_hover_text("Places with a higher priority fill first");
            if ui.button("Add places").clicked() {
                if let Some(r) = rooms.iter().find(|r| r.0 == g.0) {
                    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for p in &r.3 {
                        x0 = x0.min(p[0]);
                        y0 = y0.min(p[1]);
                        x1 = x1.max(p[0]);
                        y1 = y1.max(p[1]);
                    }
                    let m = 0.45;
                    let inside = |x: f64, y: f64| [[0.0, 0.0], [m, 0.0], [-m, 0.0], [0.0, m], [0.0, -m]].iter().all(|d| es_core::geom::point_in_poly(x + d[0], y + d[1], &r.3));
                    let mut y = y0 + m;
                    let mut added = 0;
                    while y <= y1 - m + 1e-9 && added < 8000 {
                        let mut x = x0 + m;
                        while x <= x1 - m + 1e-9 && added < 8000 {
                            if inside(x, y) {
                                let n = list.len();
                                list.push(json!({ "id": format!("pl{n}"), "floor": r.2, "x": (x * 100.0).round() / 100.0, "y": (y * 100.0).round() / 100.0, "set": g.3.trim(), "prio": *prio }));
                                added += 1;
                            }
                            x += g.1;
                        }
                        y += g.2;
                    }
                    ch |= added > 0;
                }
            }
            if ui.button("Add one on the plan").clicked() {
                want_pick = Some(Pick::Place(g.3.trim().to_string()));
            }
        });
    });
    egui::CollapsingHeader::new(RichText::new("Triggers").strong()).id_salt("su_tr").show(ui, |ui| {
        ui.label(RichText::new("A trigger is a spot that can pull people off what they are doing: an announcement, a staff member giving directions. A person who becomes aware of it may go and wait there, or switch to another behaviour. Each person uses a trigger at most once.").weak());
        let list = arr_mut(&mut app.model.extra, "triggers");
        let mut del = None;
        for (ti, t) in list.iter_mut().enumerate() {
            let Some(to) = t.as_object_mut() else { continue };
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let mut name = to.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0)).changed() {
                        to.insert("name".into(), json!(name));
                        ch = true;
                    }
                    let cur = to.get("floor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(v) = combo(ui, ("tf", ti), &cur, &floors) {
                        to.insert("floor".into(), json!(v));
                        ch = true;
                    }
                    if ui.button("×").on_hover_text("Delete this trigger").clicked() {
                        del = Some(ti);
                    }
                });
                ui.horizontal(|ui| {
                    ch |= xy_fields(ui, to);
                    if ui.small_button("Pick on the plan").clicked() {
                        want_pick = Some(Pick::Trigger(ti));
                    }
                });
                let aware = to.get("aware").and_then(|v| v.as_str()).unwrap_or("near").to_string();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Who becomes aware of it");
                    if let Some(v) = combo(ui, ("ta", ti), &aware, &[
                        ("near".into(), "People who can see it within a distance".into()),
                        ("room".into(), "People in the same room".into()),
                        ("rooms".into(), "People in the rooms ticked below".into()),
                        ("all".into(), "Everyone, anywhere".into()),
                    ]) {
                        to.insert("aware".into(), json!(v));
                        ch = true;
                    }
                    if aware == "near" {
                        let mut r = to.get("r").and_then(|v| v.as_f64()).unwrap_or(5.0);
                        if ui.add(egui::DragValue::new(&mut r).range(0.5..=200.0).speed(0.1).suffix(" m")).changed() {
                            to.insert("r".into(), json!(r));
                            ch = true;
                        }
                    }
                });
                if aware == "rooms" {
                    let mut set: Vec<String> = to.get("rooms").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    let mut c2 = false;
                    ui.horizontal_wrapped(|ui| {
                        for r in &rooms {
                            let mut on = set.contains(&r.0);
                            if ui.checkbox(&mut on, &r.1).changed() {
                                if on {
                                    set.push(r.0.clone());
                                } else {
                                    set.retain(|x| x != &r.0);
                                }
                                c2 = true;
                            }
                        }
                    });
                    if c2 {
                        to.insert("rooms".into(), json!(set));
                        ch = true;
                    }
                }
                let mut numf = |ui: &mut egui::Ui, key: &str, lab: &str, lo: f64, hi: f64, suf: &str, def: f64| {
                    let mut v = to.get(key).and_then(|v| v.as_f64()).unwrap_or(def);
                    if num_field(ui, lab, &mut v, lo, hi, 1.0, suf) {
                        to.insert(key.into(), json!(v));
                        true
                    } else {
                        false
                    }
                };
                ch |= numf(ui, "from", "Active from", 0.0, 86400.0, " s", 0.0);
                ch |= numf(ui, "until", "Active until (0 = to the end)", 0.0, 86400.0, " s", 0.0);
                ch |= numf(ui, "influence", "Share of aware people who respond", 0.0, 100.0, " %", 100.0);
                ch |= numf(ui, "delay", "They decide after", 0.0, 3600.0, " s", 0.0);
                ch |= numf(ui, "rank", "Rank (a higher rank can interrupt a lower one)", -99.0, 99.0, "", 0.0);
                let act = to.get("act").and_then(|v| v.as_str()).unwrap_or("wait").to_string();
                ui.horizontal_wrapped(|ui| {
                    ui.label("What they do");
                    if let Some(v) = combo(ui, ("tc", ti), &act, &[("wait".into(), "Go to it and wait, then carry on as before".into()), ("behaviour".into(), "Switch to a behaviour".into())]) {
                        to.insert("act".into(), json!(v));
                        ch = true;
                    }
                });
                if act == "wait" {
                    let mut numf2 = |ui: &mut egui::Ui, key: &str, lab: &str, lo: f64, hi: f64, suf: &str, def: f64| {
                        let mut v = to.get(key).and_then(|v| v.as_f64()).unwrap_or(def);
                        if num_field(ui, lab, &mut v, lo, hi, 0.1, suf) {
                            to.insert(key.into(), json!(v));
                            true
                        } else {
                            false
                        }
                    };
                    ch |= numf2(ui, "waitS", "Wait for", 0.0, 86400.0, " s", 30.0);
                    ch |= numf2(ui, "waitR", "Within this distance of it", 0.3, 50.0, " m", 1.0);
                } else {
                    let cur = to.get("behaviour").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(v) = combo(ui, ("tb", ti), &cur, &behs) {
                        to.insert("behaviour".into(), json!(v));
                        ch = true;
                    }
                    ui.label(RichText::new("End that behaviour with \"Go back to what they were doing\" if the break is temporary.").weak());
                }
                let mut set: Vec<String> = to.get("profiles").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                let mut c2 = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Profiles it applies to:");
                    for p in &profs {
                        let mut on = set.is_empty() || set.contains(&p.0);
                        if ui.checkbox(&mut on, &p.1).changed() {
                            if set.is_empty() {
                                set = profs.iter().map(|q| q.0.clone()).collect();
                            }
                            if on {
                                if !set.contains(&p.0) {
                                    set.push(p.0.clone());
                                }
                            } else {
                                set.retain(|x| x != &p.0);
                            }
                            if set.len() == profs.len() {
                                set.clear();
                            }
                            c2 = true;
                        }
                    }
                });
                if c2 {
                    to.insert("profiles".into(), json!(set));
                    ch = true;
                }
                let mut rm = to.get("remain").and_then(|v| v.as_bool()).unwrap_or(false);
                if ui.checkbox(&mut rm, "Still respond if they have moved out of range before deciding").changed() {
                    to.insert("remain".into(), json!(rm));
                    ch = true;
                }
            });
        }
        if let Some(k) = del {
            list.remove(k);
            ch = true;
        }
        if ui.button("New trigger").clicked() {
            let n = list.len() + 1;
            let mut id = format!("t{n}");
            while list.iter().any(|b| s_of(b, "id") == id) {
                id.push('x');
            }
            list.push(json!({ "id": id, "name": format!("Trigger {n}"), "floor": cur_floor, "x": 0.0, "y": 0.0, "aware": "near", "r": 5.0, "rooms": [], "from": 0, "until": 0,
                "influence": 100, "delay": 0, "rank": 0, "profiles": [], "act": "wait", "waitR": 1.0, "waitS": 30, "behaviour": "", "remain": false }));
            ch = true;
        }
    });
    for k in ["queues", "places", "triggers"] {
        if app
            .model
            .extra
            .get(k)
            .and_then(|v| v.as_array())
            .is_some_and(|a| a.is_empty())
        {
            app.model.extra.remove(k);
        }
    }
    if want_pick.is_some() {
        app.pick = want_pick;
    }
    ch
}

fn assist(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let needs: Vec<String> = app
        .model
        .profiles
        .iter()
        .filter(|p| p.extra.get("assist").and_then(|v| v.as_str()) == Some("needs"))
        .map(|p| p.name.clone())
        .collect();
    let gives: Vec<String> = app
        .model
        .profiles
        .iter()
        .filter(|p| p.extra.get("assist").and_then(|v| v.as_str()) == Some("gives"))
        .map(|p| p.name.clone())
        .collect();
    let rooms: Vec<(String, String)> =
        std::iter::once((String::new(), "The quickest exit".to_string()))
            .chain(
                app.model
                    .rooms
                    .iter()
                    .map(|r| (r.id.clone(), format!("A refuge: {}", r.name))),
            )
            .collect();
    egui::CollapsingHeader::new(RichText::new("Assisted evacuation").strong()).id_salt("su_as").show(ui, |ui| {
        ui.label(RichText::new("People who need help wait where they are. Helpers fetch the nearest, move them at the helped speed, and go back for the next.").weak());
        ui.label(format!("Need help: {}", if needs.is_empty() { "none".into() } else { needs.join(", ") }));
        ui.label(format!("Give help: {}", if gives.is_empty() { "none".into() } else { gives.join(", ") }));
        let a = obj_mut(&mut app.model.extra, "assist");
        let cur = a.get("to").and_then(|v| v.as_str()).unwrap_or("").to_string();
        ui.horizontal(|ui| {
            ui.label("Helpers take people to");
            if let Some(v) = combo(ui, "asto", &cur, &rooms) {
                a.insert("to".into(), json!(v));
                ch = true;
            }
        });
        if !needs.is_empty() && gives.is_empty() {
            ui.colored_label(WARN, "Nobody gives help, so the people who need it will not move.");
        }
    });
    ch
}

fn alarms(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let floors: Vec<(String, String, f64)> = app
        .model
        .floors
        .iter()
        .map(|f| (f.id.clone(), f.name.clone(), f.z))
        .collect();
    egui::CollapsingHeader::new(RichText::new("Alarms and phased evacuation").strong()).id_salt("su_al").show(ui, |ui| {
        ui.label(RichText::new("When each floor hears the alarm. People start once it has sounded and their own pre-movement time has passed.").weak());
        let al = obj_mut(&mut app.model.extra, "alarm");
        let by = obj_mut(al, "by");
        for (id, name, z) in floors.iter().rev() {
            let mut v = by.get(id).and_then(|x| x.as_f64()).unwrap_or(0.0);
            if num_field(ui, &format!("{name} (RL {z:.2})"), &mut v, 0.0, 36000.0, 1.0, " s") {
                set_opt(by, id, if v > 0.0 { Some(json!(v)) } else { None });
                ch = true;
            }
        }
        let mut sp = al.get("spread").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if num_field(ui, "Awareness spread (0 = off)", &mut sp, 0.0, 50.0, 0.1, " m") {
            al.insert("spread".into(), json!(sp));
            ch = true;
        }
        ui.label(RichText::new("With awareness spread, people on a floor not yet alarmed also start when they see someone moving within that distance.").weak());
    });
    ch
}

fn smoke(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    egui::CollapsingHeader::new(RichText::new("Fire & smoke").strong()).id_salt("su_sm").show(ui, |ui| {
        ui.label(RichText::new("Smoke from an FDS run: the .fds input (device positions) and its _devc.csv. Visibility, CO, CO2 and O2 volume fraction devices are read.").weak());
        #[cfg(not(target_arch = "wasm32"))]
        if ui.button("Import an FDS run (.fds and _devc.csv)…").clicked() {
            if let Some(files) = rfd::FileDialog::new().add_filter("FDS input and device output", &["fds", "csv"]).pick_files() {
                let fds = files.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fds")));
                let csv = files.iter().find(|p| p.to_string_lossy().to_lowercase().ends_with("devc.csv")).or_else(|| files.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))));
                match (fds, csv) {
                    (Some(f), Some(c)) => {
                        let name = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        match (std::fs::read_to_string(f), std::fs::read_to_string(c)) {
                            (Ok(a), Ok(b)) => match smoke_from_files(&mut app.model, &name, &a, &b) {
                                Ok(n) => {
                                    app.toast = Some((format!("{n} smoke devices read from {name}."), ui.ctx().input(|i| i.time) + 4.0));
                                    ch = true;
                                }
                                Err(e) => app.toast = Some((e, ui.ctx().input(|i| i.time) + 6.0)),
                            },
                            _ => app.toast = Some(("Those files could not be read.".into(), ui.ctx().input(|i| i.time) + 6.0)),
                        }
                    }
                    _ => app.toast = Some(("Pick both files: the .fds input and its _devc.csv output.".into(), ui.ctx().input(|i| i.time) + 6.0)),
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        ui.label("Drop the .fds and _devc.csv files onto the window together.");
        let Some(sm) = app.model.extra.get_mut("smoke").and_then(|v| v.as_object_mut()) else {
            ui.label("No smoke data yet.");
            return;
        };
        let devs = sm.get("dev").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let count = |q: &str| devs.iter().filter(|d| s_of(d, "q") == q).count();
        let times: Vec<f64> = sm.get("times").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
        ui.label(format!(
            "{} · visibility {} · CO {} · CO2 {} · O2 {} · {:.0}–{:.0} s",
            sm.get("name").and_then(|v| v.as_str()).unwrap_or("FDS run"),
            count("vis"),
            count("co"),
            count("co2"),
            count("o2"),
            times.first().copied().unwrap_or(0.0),
            times.last().copied().unwrap_or(0.0)
        ));
        fn b(sm: &mut Map<String, Value>, ui: &mut egui::Ui, k: &str, lab: &str, def: bool) -> bool {
            let mut v = sm.get(k).and_then(|x| x.as_bool()).unwrap_or(def);
            if ui.checkbox(&mut v, lab).changed() {
                sm.insert(k.into(), json!(v));
                return true;
            }
            false
        }
        #[allow(clippy::too_many_arguments)]
        fn f(sm: &mut Map<String, Value>, ui: &mut egui::Ui, k: &str, lab: &str, def: f64, lo: f64, hi: f64, unit: &str) -> bool {
            let mut v = sm.get(k).and_then(|x| x.as_f64()).unwrap_or(def);
            if num_field(ui, lab, &mut v, lo, hi, 0.01, unit) {
                sm.insert(k.into(), json!(v));
                return true;
            }
            false
        }
        ch |= b(sm, ui, "on", "Use this smoke in runs", true);
        ch |= b(sm, ui, "fedOn", "Work out each person's FED", true);
        ch |= b(sm, ui, "slowOn", "Slow people down where visibility is poor", false);
        ch |= f(sm, ui, "dx", "X offset", 0.0, -1e5, 1e5, " m");
        ch |= f(sm, ui, "dy", "Y offset", 0.0, -1e5, 1e5, " m");
        ch |= f(sm, ui, "dz", "Z offset", 0.0, -1e4, 1e4, " m");
        ch |= f(sm, ui, "o2lim", "Oxygen limit", 19.5, 10.0, 21.0, " %");
        ch |= f(sm, ui, "v1", "Slowing starts below", 3.0, 0.1, 30.0, " m");
        let mut has_v0 = sm.get("v0").and_then(|x| x.as_f64()).is_some();
        if ui.checkbox(&mut has_v0, "Visibility where the minimum speed is reached is set").changed() {
            sm.insert("v0".into(), if has_v0 { json!(0.0) } else { Value::Null });
            ch = true;
        }
        if has_v0 {
            ch |= f(sm, ui, "v0", "Minimum speed reached at", 0.0, 0.0, 30.0, " m");
        } else if sm.get("slowOn").and_then(|x| x.as_bool()) == Some(true) {
            ui.colored_label(WARN, "Set the visibility at which the minimum speed is reached, or no slowing is applied (our sources do not give it).");
        }
        ch |= f(sm, ui, "vmin", "Minimum speed", 0.2, 0.05, 2.0, " m/s");
        ui.label(RichText::new("FED by Purser's method as FDS computes it (FDS User's Guide, NIST SP 1019); the 19.5% oxygen limit is Pathfinder's default. Slowing: own speed down to the start visibility, then evenly down to the minimum speed (Pathfinder Technical Reference, after Fridolf et al. 2019).").weak());
        if ui.button("Remove the smoke data").clicked() {
            app.model.extra.remove("smoke");
            ch = true;
        }
    });
    ch
}

fn scenarios(app: &mut App, ui: &mut egui::Ui) -> bool {
    let mut ch = false;
    let exits: Vec<(String, String)> = app
        .model
        .exits
        .iter()
        .map(|e| (e.id.clone(), e.name.clone()))
        .collect();
    egui::CollapsingHeader::new(RichText::new("Scenarios").strong()).id_salt("su_sc").show(ui, |ui| {
        ui.label(RichText::new("Variations to compare. Run uses the active one; the model itself is not changed.").weak());
        let mut active = app.model.extra.get("activeScenario").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let a0 = active.clone();
        ui.radio_value(&mut active, String::new(), "As drawn (no changes)");
        let list = arr_mut(&mut app.model.extra, "scenarios");
        let mut del = None;
        for (k, q) in list.iter_mut().enumerate() {
            let Some(qo) = q.as_object_mut() else { continue };
            let id = qo.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut active, id.clone(), "");
                    let mut name = qo.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if ui.text_edit_singleline(&mut name).changed() {
                        qo.insert("name".into(), json!(name));
                        ch = true;
                    }
                    if ui.button("×").clicked() {
                        del = Some((k, id.clone()));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Exits blocked:");
                    let mut set: Vec<String> = qo.get("blocked").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    let mut c2 = false;
                    for (eid, en) in &exits {
                        let mut on = set.contains(eid);
                        if ui.checkbox(&mut on, en).changed() {
                            if on {
                                set.push(eid.clone());
                            } else {
                                set.retain(|x| x != eid);
                            }
                            c2 = true;
                        }
                    }
                    if c2 {
                        qo.insert("blocked".into(), json!(set));
                        ch = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Movement");
                    let cur = qo.get("mode").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(v) = combo(ui, ("scm", k), &cur, &[("".into(), "As in the project".into()), ("steering".into(), "Steering".into()), ("sfpe".into(), "SFPE".into())]) {
                        qo.insert("mode".into(), json!(v));
                        ch = true;
                    }
                });
                let mut x = qo.get("extraPre").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if num_field(ui, "Extra pre-movement for everyone", &mut x, 0.0, 3600.0, 1.0, " s") {
                    qo.insert("extraPre".into(), json!(x));
                    ch = true;
                }
                for (key, lab) in [("alarms", "Use the floor alarm times"), ("smoke", "Use the smoke")] {
                    let mut v = qo.get(key).and_then(|v| v.as_bool()) != Some(false);
                    if ui.checkbox(&mut v, lab).changed() {
                        qo.insert(key.into(), json!(v));
                        ch = true;
                    }
                }
            });
        }
        if let Some((k, id)) = del {
            list.remove(k);
            if active == id {
                active.clear();
            }
            ch = true;
        }
        ui.horizontal(|ui| {
            if ui.button("New scenario").clicked() {
                let n = list.len() + 1;
                let mut id = format!("sc{n}");
                while list.iter().any(|q| s_of(q, "id") == id) {
                    id.push('x');
                }
                list.push(json!({ "id": id, "name": format!("Scenario {n}"), "blocked": [], "mode": "", "alarms": true, "smoke": true, "extraPre": 0 }));
                ch = true;
            }
            if exits.len() > 1 && ui.button("One scenario per blocked exit").clicked() {
                for (eid, en) in &exits {
                    let mut id = format!("sc_{eid}");
                    while list.iter().any(|q| s_of(q, "id") == id) {
                        id.push('x');
                    }
                    list.push(json!({ "id": id, "name": format!("{en} blocked"), "blocked": [eid], "mode": "", "alarms": true, "smoke": true, "extraPre": 0 }));
                }
                ch = true;
            }
        });
        if active != a0 {
            app.model.extra.insert("activeScenario".into(), json!(active));
            ch = true;
        }
    });
    ch
}

fn repeats(app: &mut App, ui: &mut egui::Ui) {
    let names = scenario_names(&app.model);
    egui::CollapsingHeader::new(RichText::new("Repeated runs").strong()).id_salt("su_rp").show(ui, |ui| {
        ui.label(RichText::new("Each run uses another random seed (start positions, speeds and pre-movement times change).").weak());
        let r = &mut app.repeats;
        let mut go = false;
        ui.horizontal_wrapped(|ui| {
            for (id, nm) in &names {
                let mut on = r.picks.contains(id);
                if ui.checkbox(&mut on, nm).changed() {
                    if on {
                        r.picks.push(id.clone());
                    } else {
                        r.picks.retain(|x| x != id);
                    }
                }
            }
        });
        let mut n = r.n as f64;
        if num_field(ui, "Runs each", &mut n, 1.0, 100.0, 0.2, "") {
            r.n = n.round().clamp(1.0, 100.0) as usize;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!r.busy, egui::Button::new("Run them")).clicked() {
                go = true;
            }
            if ui.add_enabled(r.busy, egui::Button::new("Stop")).clicked() {
                r.stop = true;
            }
        });
        if go {
            // the engine picked in the top bar, unless a scenario sets its own
            let mut m = app.model.clone();
            if app.engine > 0 {
                m.params.mode = if app.engine == 1 { "sfpe".into() } else { "steering".into() };
            }
            app.repeats.begin(&m);
        }
        let r = &app.repeats;
        if !r.status.is_empty() {
            ui.label(&r.status);
        }
        if !r.rows.is_empty() {
            egui::Grid::new("reps").striped(true).num_columns(8).show(ui, |ui| {
                for h in ["Scenario", "Runs", "Mean s", "SD", "Min", "Max", "95th", "FED max"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for row in &r.rows {
                    ui.label(&row.name);
                    if let Some(e) = &row.err {
                        ui.colored_label(WARN, e);
                        ui.end_row();
                        continue;
                    }
                    let t = &row.times;
                    ui.label(t.len().to_string());
                    if t.is_empty() {
                        ui.end_row();
                        continue;
                    }
                    for v in [mean(t), sd(t), t.iter().cloned().fold(f64::INFINITY, f64::min), t.iter().cloned().fold(0.0, f64::max), pct(t, 0.95)] {
                        ui.label(RichText::new(format!("{v:.1}")).monospace());
                    }
                    ui.label(if row.fed.is_empty() { "—".into() } else { format!("{:.3}", row.fed.iter().cloned().fold(0.0, f64::max)) });
                    ui.end_row();
                }
            });
            let unseated: usize = r.rows.iter().map(|x| x.unseated).sum();
            if let Some(c) = r.rows.iter().find_map(|x| x.caution) {
                ui.colored_label(WARN, RichText::new(format!("{c} ({unseated} run(s).)")).strong());
            }
            let stalled: usize = r.rows.iter().map(|x| x.stalled).sum();
            if stalled > 0 {
                ui.colored_label(WARN, format!("{stalled} run(s) stopped early (nobody left for 240 s)."));
            }
            ui.label(RichText::new("95th percentile by nearest rank.").weak());
        }
    });
}

/// Room properties: people arriving over time (same keys as the web app).
pub fn arrivals(
    r: &mut es_core::model::Room,
    profiles: &[es_core::model::Profile],
    ui: &mut egui::Ui,
) -> bool {
    let mut ch = false;
    ui.separator();
    ui.label(RichText::new("People arriving over time").strong());
    let a = obj_mut(&mut r.extra, "arrivals");
    let mut c = a.get("count").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let mut rate = a.get("rate").and_then(|v| v.as_f64()).unwrap_or(1.0);
    let mut from = a.get("from").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if num_field(ui, "How many", &mut c, 0.0, 50000.0, 1.0, "") {
        a.insert("count".into(), json!(c.round()));
        ch = true;
    }
    if num_field(ui, "People per second", &mut rate, 0.01, 100.0, 0.01, "") {
        a.insert("rate".into(), json!(rate));
        ch = true;
    }
    if num_field(ui, "From", &mut from, 0.0, 36000.0, 1.0, " s") {
        a.insert("from".into(), json!(from));
        ch = true;
    }
    let opts: Vec<(String, String)> = profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let cur = a
        .get("profile")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| profiles.first().map(|p| p.id.clone()).unwrap_or_default());
    ui.horizontal(|ui| {
        ui.label("Profile");
        if let Some(v) = combo(ui, "arrp", &cur, &opts) {
            a.insert("profile".into(), json!(v));
            ch = true;
        }
    });
    if !a.contains_key("profile") {
        if let Some(p) = profiles.first() {
            a.insert("profile".into(), json!(p.id));
        }
    }
    if c <= 0.0 && !ch {
        // nothing set: keep the room clean
        r.extra.remove("arrivals");
    }
    ch
}

/// Room properties: who is in the room (main profile and mix), as the web app stores it.
pub fn room_people(
    r: &mut es_core::model::Room,
    profiles: &[es_core::model::Profile],
    ui: &mut egui::Ui,
) -> bool {
    let mut ch = false;
    let opts: Vec<(String, String)> = profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let mix: Vec<(String, f64)> = r
        .extra
        .get("mix")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|m| (s_of(m, "p").to_string(), f_of(m, "pct").unwrap_or(0.0)))
                .collect()
        })
        .unwrap_or_default();
    if mix.is_empty() {
        let cur = r
            .extra
            .get("profile")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| profiles.first().map(|p| p.id.clone()).unwrap_or_default());
        ui.horizontal(|ui| {
            ui.label("Profile");
            if let Some(v) = combo(ui, "roomp", &cur, &opts) {
                r.extra.insert("profile".into(), json!(v));
                ch = true;
            }
        });
        if profiles.len() > 1 && ui.small_button("Mix profiles…").clicked() {
            r.extra
                .insert("mix".into(), json!([{ "p": cur, "pct": 100 }]));
            ch = true;
        }
    } else {
        ui.label("Profile mix (% of the room)");
        let mut m2 = mix.clone();
        let mut del = None;
        for (k, (p, pc)) in m2.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if let Some(v) = combo(ui, ("mixp", k), p, &opts) {
                    *p = v;
                    ch = true;
                }
                ch |= ui
                    .add(egui::DragValue::new(pc).range(0.0..=100.0).suffix(" %"))
                    .changed();
                if ui.small_button("×").clicked() {
                    del = Some(k);
                }
            });
        }
        if let Some(k) = del {
            m2.remove(k);
            ch = true;
        }
        if ui.small_button("Add a profile to the mix").clicked() {
            m2.push((profiles[0].id.clone(), 0.0));
            ch = true;
        }
        if ch {
            if m2.is_empty() {
                r.extra.remove("mix");
            } else {
                r.extra.insert(
                    "mix".into(),
                    json!(m2
                        .iter()
                        .map(|(p, pc)| json!({ "p": p, "pct": pc }))
                        .collect::<Vec<_>>()),
                );
            }
        }
        let tot: f64 = m2.iter().map(|x| x.1).sum();
        if (tot - 100.0).abs() > 0.5 {
            ui.colored_label(WARN, format!("The mix adds up to {tot:.0}%."));
        }
    }
    ch
}

/// What an IFC import found, for the window shown afterwards.
pub struct IfcNote {
    pub title: String,
    pub rows: Vec<(&'static str, usize)>,
    pub notes: Vec<String>,
}
/// Replace the building with the storeys, rooms, doors, final exits and stairs of an IFC file (one undo step).
pub fn import_ifc(app: &mut App, text: &str, name: &str) -> String {
    let r = match es_core::ifc::read(text) {
        Ok(r) => r,
        Err(e) => return format!("{name}: {e}"),
    };
    if r.spaces.is_empty() && r.walls.is_empty() {
        return format!(
            "{name}: no rooms (IfcSpace) or walls found. In Revit, export with rooms included."
        );
    }
    let code = app
        .model
        .extra
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("NCC")
        .to_string();
    let prof = app
        .model
        .profiles
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_default();
    // 0.175 m riser and 0.25 m going: the same drawing defaults as a stair drawn by hand
    let b = es_core::ifc::build(&r, name, &code, &prof, 0.175, 0.25);
    app.push_undo();
    let plural = |n: usize, one: &str, many: &str| {
        if n > 1 {
            many.to_string()
        } else {
            one.to_string()
        }
    };
    let mut notes = vec![];
    if b.skipped_doors > 0 {
        notes.push(format!("{} {} no room on either side and {} left out (rooms missing from the export, or doors in curtain walls).", b.skipped_doors, plural(b.skipped_doors, "door had", "doors had"), plural(b.skipped_doors, "was", "were")));
    }
    if b.exits.is_empty() {
        notes.push("No final exits found: a door with a room on one side only becomes an exit. Add exits with the Exit tool.".into());
    }
    let half = b.links.iter().filter(|l| l.speed_mod < 1.0).count();
    if half > 0 {
        notes.push(format!("{half} {} more than one flight (e.g. a switchback). Each is drawn along its longest flight between the two storeys, and slowed in proportion so the walking distance matches.", plural(half, "stair has", "stairs have")));
    }
    let no_ris = b
        .links
        .iter()
        .filter(|l| {
            l.extra["fromIfc"]["riserFound"] != true || l.extra["fromIfc"]["treadFound"] != true
        })
        .count();
    if no_ris > 0 {
        notes.push(format!("{no_ris} {} gave no riser or going in the IFC, so the drawing defaults were used. Check them in each stair's properties.", plural(no_ris, "stair", "stairs")));
    }
    if r.lifts > 0 {
        notes.push(format!(
            "{} {} found but not imported. Add lifts with the Lift tool.",
            r.lifts,
            plural(r.lifts, "lift was", "lifts were")
        ));
    }
    notes.push(format!(
        "Room uses were guessed from the room names ({}). Check each room's use and area per person; every factor drives the occupant load.",
        b.uses.iter().map(|(u, n)| format!("{n} × {u}")).collect::<Vec<_>>().join("; ")
    ));
    notes.extend(r.warnings.iter().take(8).cloned());
    let turned = if b.rot_deg != 0.0 {
        format!(
            " · plan turned {}° so the walls run square to the screen",
            -b.rot_deg
        )
    } else {
        String::new()
    };
    let rows = vec![
        ("Storeys", b.floors.len()),
        ("Rooms", b.rooms.len()),
        ("Doors", b.doors.len()),
        ("Final exits", b.exits.len()),
        ("Stairs", b.links.len()),
        ("Walls (background)", r.walls.len()),
    ];
    let msg = format!(
        "{name}: {} storeys, {} rooms, {} doors, {} final exits, {} stairs.",
        b.floors.len(),
        b.rooms.len(),
        b.doors.len(),
        b.exits.len(),
        b.links.len()
    );
    app.ifc_note = Some(IfcNote {
        title: format!("{name} · {} · units {}{turned}", r.schema, r.unit_name),
        rows,
        notes,
    });
    let m = &mut app.model;
    m.floors = b.floors;
    m.rooms = b.rooms;
    m.doors = b.doors;
    m.exits = b.exits;
    m.links = b.links;
    m.obstacles.clear();
    for k in ["elevators", "regions", "people", "views"] {
        if m.extra.contains_key(k) {
            m.extra.insert(k.into(), json!([]));
        }
    }
    m.extra.insert("scaleKnown".into(), json!(true));
    app.floor = 0;
    app.sel = None;
    app.cam.fitted = false;
    let stem = name
        .strip_suffix(".ifc")
        .or(name.strip_suffix(".IFC"))
        .unwrap_or(name);
    app.name = stem.to_string();
    msg
}
/// The summary shown after an IFC import.
pub fn ifc_window(app: &mut App, ctx: &egui::Context) {
    let Some(n) = &app.ifc_note else { return };
    let mut open = true;
    let mut close = false;
    egui::Window::new("Imported from Revit (IFC)")
        .open(&mut open)
        .collapsible(false)
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.label(&n.title);
            egui::Grid::new("ifc_rows")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for (a, b) in &n.rows {
                        ui.label(*a);
                        ui.strong(b.to_string());
                        ui.end_row();
                    }
                });
            for t in &n.notes {
                ui.label(egui::RichText::new(t).color(egui::Color32::from_rgb(0x8a, 0x5a, 0x00)));
            }
            if ui.button("Close").clicked() {
                close = true;
            }
        });
    if !open || close {
        app.ifc_note = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Repeated runs start a stadium the way a single run does: from its seats, and with a count of the runs that
    /// could not.
    #[test]
    fn repeated_runs_of_a_stadium_start_at_the_seats() {
        let m = Model::from_json(include_str!(
            "../../engines/tests/data/stadium/sketch_small_run.json"
        ))
        .unwrap();
        let once = es_engines::seated::run(&m, 7200.0)
            .unwrap()
            .0
            .summary()
            .time;
        let mut with_person = m.clone();
        with_person.extra.insert(
            "people".into(),
            json!([{ "id": "q1", "x": 0.0, "y": -10.6, "floor": m.floors[0].id, "profile": m.profiles[0].id }]),
        );
        for (m, unseated) in [(&m, 0), (&with_person, 1)] {
            let mut r = Repeats {
                n: 1,
                ..Default::default()
            };
            r.begin(m);
            while r.tick() {}
            assert_eq!(r.rows[0].times.len(), 1);
            assert_eq!(r.rows[0].unseated, unseated);
            assert_eq!(r.rows[0].caution.is_some(), unseated > 0);
            if unseated == 0 {
                assert!((r.rows[0].times[0] - once).abs() < 0.05);
            }
        }
    }
}
