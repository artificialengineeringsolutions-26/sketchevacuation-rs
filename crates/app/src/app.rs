//! Application state, menus, side panels (properties, widths, results) and editing actions.
use crate::{plan, run, view3d};
use egui::{Color32, RichText};
use es_core::{geom, highrise, loads, Model, Obstacle, Opening, Pt, Room};
use es_engines::hydraulic;
use serde_json::Map;

pub const SAMPLE: &str = include_str!("../../engines/tests/data/sample.json");

/// (id, name, width, depth, height, colour): generic furniture sizes for drawing.
pub const FURN: &[(&str, &str, f64, f64, f64, Color32)] = &[
    (
        "desk",
        "Desk 1.6 × 0.8",
        1.6,
        0.8,
        0.72,
        Color32::from_rgb(160, 120, 74),
    ),
    (
        "table",
        "Table 1.2 × 0.8",
        1.2,
        0.8,
        0.72,
        Color32::from_rgb(160, 120, 74),
    ),
    (
        "meeting",
        "Meeting table 2.4 × 1.2",
        2.4,
        1.2,
        0.72,
        Color32::from_rgb(140, 106, 67),
    ),
    (
        "chair",
        "Chair 0.5 × 0.5",
        0.5,
        0.5,
        0.9,
        Color32::from_rgb(77, 106, 140),
    ),
    (
        "sofa",
        "Sofa 2.0 × 0.9",
        2.0,
        0.9,
        0.8,
        Color32::from_rgb(122, 90, 140),
    ),
    (
        "bed",
        "Bed 1.5 × 2.0",
        1.5,
        2.0,
        0.6,
        Color32::from_rgb(106, 140, 122),
    ),
    (
        "shelving",
        "Shelving 1.0 × 0.4",
        1.0,
        0.4,
        2.0,
        Color32::from_rgb(125, 116, 98),
    ),
    (
        "counter",
        "Counter 2.0 × 0.6",
        2.0,
        0.6,
        1.05,
        Color32::from_rgb(140, 125, 98),
    ),
    (
        "column",
        "Column 0.6 × 0.6",
        0.6,
        0.6,
        3.0,
        Color32::from_rgb(154, 160, 166),
    ),
    (
        "box",
        "Box 1 × 1",
        1.0,
        1.0,
        1.0,
        Color32::from_rgb(138, 143, 152),
    ),
    (
        "wall",
        "Wall",
        0.2,
        0.2,
        2.7,
        Color32::from_rgb(138, 143, 152),
    ),
];

pub fn furn_rect(i: usize, c: Pt, rot: bool) -> Vec<Pt> {
    let f = FURN[i];
    let (w, d) = if rot { (f.3, f.2) } else { (f.2, f.3) };
    vec![
        [c[0] - w / 2.0, c[1] - d / 2.0],
        [c[0] + w / 2.0, c[1] - d / 2.0],
        [c[0] + w / 2.0, c[1] + d / 2.0],
        [c[0] - w / 2.0, c[1] + d / 2.0],
    ]
}

/// The 3D pieces of an obstruction: (outline, z0, z1) prisms, same rules as the web app.
pub fn shape3d(kind: &str, p: &[Pt], h: f32, shapes: bool) -> Vec<(Vec<Pt>, f32, f32)> {
    if !shapes
        || p.len() != 4
        || matches!(
            kind,
            "" | "wall" | "box" | "column" | "shelving" | "counter"
        )
    {
        return vec![(p.to_vec(), 0.0, h)];
    }
    let c = [
        p.iter().map(|q| q[0]).sum::<f64>() / 4.0,
        p.iter().map(|q| q[1]).sum::<f64>() / 4.0,
    ];
    let lp = |a: Pt, b: Pt, t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    match kind {
        "desk" | "table" | "meeting" => {
            let mut v = vec![(p.to_vec(), h - 0.04, h)];
            for q in p {
                let l = [c[0] + (q[0] - c[0]) * 0.86, c[1] + (q[1] - c[1]) * 0.86];
                v.push((
                    vec![
                        [l[0] - 0.03, l[1] - 0.03],
                        [l[0] + 0.03, l[1] - 0.03],
                        [l[0] + 0.03, l[1] + 0.03],
                        [l[0] - 0.03, l[1] + 0.03],
                    ],
                    0.0,
                    h - 0.04,
                ));
            }
            v
        }
        _ => {
            let (a, b, cc, d) = if geom::len(p[0], p[1]) >= geom::len(p[1], p[2]) {
                (p[0], p[1], p[2], p[3])
            } else {
                (p[1], p[2], p[3], p[0])
            };
            match kind {
                "sofa" | "chair" => {
                    let t = if kind == "sofa" { 0.25 } else { 0.2 };
                    vec![
                        (p.to_vec(), 0.0, 0.45),
                        (vec![a, b, lp(b, cc, t), lp(a, d, t)], 0.45, h),
                    ]
                }
                "bed" => vec![
                    (p.to_vec(), 0.0, h),
                    (vec![a, b, lp(b, cc, 0.08), lp(a, d, 0.08)], h, h + 0.4),
                ],
                _ => vec![(p.to_vec(), 0.0, h)],
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Room,
    Door,
    Exit,
    Stair,
    Obstruction,
    Furniture,
    Wall,
    People,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sel {
    Room(usize),
    Door(usize),
    Exit(usize),
    Link(usize),
    Obstacle(usize),
    /// a person placed one by one (index into the project's `people`)
    Person(usize),
}
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Plan,
    View3d,
    /// the stadium sketch: a field and stands drawn on a plan
    Stadium,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Props,
    Setup,
    Widths,
    Results,
}

pub struct App {
    pub model: Model,
    pub name: String,
    pub floor: usize,
    pub tool: Tool,
    pub sel: Option<Sel>,
    pub view: View,
    pub side: Side,
    pub cam: plan::Cam,
    pub cam3: view3d::Cam3,
    pub draft: Vec<Pt>,
    pub drag_obj: Option<(Sel, Pt)>,
    pub cursor: Pt,
    pub labels: bool,
    pub furn: usize,
    pub furn_rot: bool,
    pub wall_t: f64,
    pub stair_w: f64,
    /// People tool: how many per click, spacing (m) and profile id
    /// exit-width report: target value, in minutes (else seconds), widest exit left out
    pub need_v: f64,
    pub need_min: bool,
    pub need_discount: bool,
    pub ppl_n: usize,
    pub ppl_gap: f64,
    pub ppl_prof: String,
    pub undo: Vec<Model>,
    pub redo: Vec<Model>,
    pub result: Option<hydraulic::Result>,
    /// 0 = hydraulic, 1 = SFPE agents, 2 = steering agents
    pub engine: usize,
    pub agents: Option<run::RunState>,
    pub show_highrise: bool,
    pub hr: highrise::Options,
    pub toast: Option<(String, f64)>,
    pub repeats: crate::setup::Repeats,
    /// what the next click on the plan sets (a queue point, a place, a trigger, a step's point)
    pub pick: Option<crate::setup::Pick>,
    /// room, spacing along, spacing between rows and set name for "Add places"
    pub place_gen: (String, f64, f64, String),
    pub place_prio: i32,
    pub verify: crate::verify::Verify,
    /// What the last IFC import found: (title line, counts, notes).
    pub ifc_note: Option<crate::setup::IfcNote>,
    pub widths_kind: usize,
    /// Stadium sketch view and generator window
    pub stadium: crate::stadium::StadiumUi,
    /// heading and stride of each person for the 3D figures
    pub fig: crate::figures::Motion,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        cc.egui_ctx.set_style(style);
        cc.egui_ctx.set_visuals(egui::Visuals::light());
        let mut app =
            Self::with_model(Model::from_json(SAMPLE).expect("sample"), "Sample building");
        // a DXF drawing named on the command line is placed on the first floor
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = std::env::args()
            .nth(1)
            .filter(|a| a.to_lowercase().ends_with(".dxf"))
        {
            let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).to_string();
            let n = std::path::Path::new(&p)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let msg = crate::setup::import_dxf(&mut app, &text, &n);
            app.say(&cc.egui_ctx, msg);
        }
        // an IFC model named on the command line replaces the sample building
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = std::env::args()
            .nth(1)
            .filter(|a| a.to_lowercase().ends_with(".ifc"))
        {
            let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).to_string();
            let n = std::path::Path::new(&p)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let msg = crate::setup::import_ifc(&mut app, &text, &n);
            app.say(&cc.egui_ctx, msg);
        }
        // a project named on the command line (or opened with the program from Explorer)
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = std::env::args()
            .nth(1)
            .filter(|a| a.to_lowercase().ends_with(".json"))
        {
            match std::fs::read_to_string(&p) {
                Ok(t) => {
                    let n = std::path::Path::new(&p)
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    app.open_text(&cc.egui_ctx, &t, &n);
                }
                Err(e) => app.say(&cc.egui_ctx, format!("Could not read {p}: {e}")),
            }
        }
        // SKETCHEVAC_START=highrise opens on a built 20-storey example in 3D (used for screenshots and demos)
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var("SKETCHEVAC_START").as_deref() == Ok("run") {
            app.engine = if std::env::var("SKETCHEVAC_ENGINE").as_deref() == Ok("sfpe") {
                1
            } else {
                2
            };
            app.run(&cc.egui_ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var("SKETCHEVAC_START").as_deref() == Ok("highrise") {
            app.hr.storeys = 20;
            let b = highrise::build(&app.hr, &app.model);
            app.model = b.model;
            app.view = View::View3d;
            if let Ok(e) = std::env::var("SKETCHEVAC_ENGINE") {
                app.engine = match e.as_str() {
                    "hydraulic" => 0,
                    "sfpe" => 1,
                    _ => 2,
                };
            }
            app.run(&cc.egui_ctx);
        }
        app
    }
    pub fn with_model(model: Model, name: &str) -> Self {
        App {
            model,
            name: name.into(),
            floor: 0,
            tool: Tool::Select,
            sel: None,
            view: View::Plan,
            side: Side::Props,
            cam: plan::Cam::default(),
            cam3: view3d::Cam3::default(),
            draft: vec![],
            drag_obj: None,
            pick: None,
            place_gen: (String::new(), 0.6, 1.0, "A".into()),
            place_prio: 0,
            verify: Default::default(),
            ifc_note: None,
            cursor: [0.0, 0.0],
            labels: true,
            furn: 0,
            furn_rot: false,
            wall_t: 0.2,
            stair_w: 1.2,
            need_v: 2.5,
            need_min: true,
            need_discount: false,
            ppl_n: 1,
            ppl_gap: 0.7,
            ppl_prof: String::new(),
            undo: vec![],
            redo: vec![],
            result: None,
            engine: 2,
            agents: None,
            show_highrise: false,
            hr: highrise::Options::default(),
            toast: None,
            repeats: Default::default(),
            widths_kind: 0,
            stadium: Default::default(),
            fig: Default::default(),
        }
    }
    fn fid(&self) -> String {
        self.model.floors[self.floor].id.clone()
    }
    fn uid(&self) -> String {
        format!(
            "r{}",
            self.model.rooms.len()
                + self.model.doors.len()
                + self.model.exits.len()
                + self.model.links.len()
                + self.model.obstacles.len()
                + self.undo.len() * 1000
                + 1
        )
    }
    pub fn say(&mut self, ctx: &egui::Context, s: impl Into<String>) {
        self.toast = Some((s.into(), ctx.input(|i| i.time) + 4.0));
    }
    pub fn push_undo(&mut self) {
        self.undo.push(self.model.clone());
        if self.undo.len() > 80 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.result = None;
        self.agents = None;
    }
    pub fn finish_poly(&mut self) {
        if self.draft.len() < 3 {
            return;
        }
        self.push_undo();
        let pts = std::mem::take(&mut self.draft);
        let fid = self.fid();
        let id = self.uid();
        if self.tool == Tool::Room {
            let mut extra = Map::new();
            extra.insert(
                "profile".into(),
                serde_json::Value::String(
                    self.model
                        .profiles
                        .first()
                        .map(|p| p.id.clone())
                        .unwrap_or_default(),
                ),
            );
            extra.insert("speedMod".into(), 1.into());
            let name = format!("Room {}", self.model.rooms.len() + 1);
            self.model.rooms.push(Room {
                id,
                floor: fid,
                name,
                pts,
                usage: "Office".into(),
                factor: 10.0,
                extra,
                ..Default::default()
            });
            self.sel = Some(Sel::Room(self.model.rooms.len() - 1));
        } else {
            self.model.obstacles.push(Obstacle {
                id,
                floor: fid,
                pts,
                kind: None,
                h: Some(1.0),
                extra: Map::new(),
            });
            self.sel = Some(Sel::Obstacle(self.model.obstacles.len() - 1));
        }
    }
    pub fn finish_two(&mut self, a: Pt, b: Pt) {
        self.push_undo();
        let fid = self.fid();
        let id = self.uid();
        match self.tool {
            Tool::Door => {
                let mut extra = Map::new();
                extra.insert("flow".into(), 0.into());
                extra.insert("oneway".into(), 0.into());
                extra.insert("wait".into(), 0.into());
                self.model.doors.push(Opening {
                    id,
                    floor: fid,
                    name: String::new(),
                    a,
                    b,
                    extra,
                });
                self.draft.clear();
            }
            Tool::Exit => {
                let name = format!("Exit {}", self.model.exits.len() + 1);
                self.model.exits.push(Opening {
                    id,
                    floor: fid,
                    name,
                    a,
                    b,
                    extra: Map::new(),
                });
                self.draft.clear();
            }
            Tool::Wall => {
                let l = geom::len(a, b).max(1e-6);
                let (nx, ny) = (
                    -(b[1] - a[1]) / l * self.wall_t / 2.0,
                    (b[0] - a[0]) / l * self.wall_t / 2.0,
                );
                let pts = vec![
                    [a[0] + nx, a[1] + ny],
                    [b[0] + nx, b[1] + ny],
                    [b[0] - nx, b[1] - ny],
                    [a[0] - nx, a[1] - ny],
                ];
                let h = self.model.floors[self.floor].h.max(2.4);
                self.model.obstacles.push(Obstacle {
                    id,
                    floor: fid,
                    pts,
                    kind: Some("wall".into()),
                    h: Some(h),
                    extra: Map::new(),
                });
                self.draft = vec![b];
            }
            Tool::Stair => {
                if self.floor + 1 >= self.model.floors.len() {
                    self.undo.pop();
                    self.draft.clear();
                    return;
                }
                let up = self.model.floors[self.floor + 1].id.clone();
                let name = format!("Stair {}", self.model.links.len() + 1);
                self.model.links.push(es_core::Link {
                    id,
                    kind: "stair".into(),
                    name,
                    floor_a: fid,
                    floor_b: up,
                    a,
                    b,
                    width: self.stair_w,
                    riser: 0.175,
                    tread: 0.25,
                    oneway: 0,
                    speed_mod: 1.0,
                    extra: Map::new(),
                });
                self.draft.clear();
            }
            _ => self.draft.clear(),
        }
    }
    pub fn place_furniture(&mut self, p: Pt) {
        self.push_undo();
        let f = FURN[self.furn];
        let id = self.uid();
        let fid = self.fid();
        self.model.obstacles.push(Obstacle {
            id,
            floor: fid,
            pts: furn_rect(self.furn, p, self.furn_rot),
            kind: Some(f.0.into()),
            h: Some(f.4),
            extra: Map::new(),
        });
    }
    pub fn move_sel(&mut self, s: Sel, dx: f64, dy: f64) {
        let mv = |p: &mut Pt| {
            p[0] += dx;
            p[1] += dy;
        };
        let m = &mut self.model;
        match s {
            Sel::Room(i) => m.rooms[i].pts.iter_mut().for_each(mv),
            Sel::Obstacle(i) => m.obstacles[i].pts.iter_mut().for_each(mv),
            Sel::Door(i) => {
                mv(&mut m.doors[i].a);
                mv(&mut m.doors[i].b)
            }
            Sel::Exit(i) => {
                mv(&mut m.exits[i].a);
                mv(&mut m.exits[i].b)
            }
            Sel::Link(i) => {
                mv(&mut m.links[i].a);
                mv(&mut m.links[i].b)
            }
            Sel::Person(i) => {
                if let Some(p) = m.extra.get_mut("people").and_then(|v| v.get_mut(i)) {
                    let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
                    p["x"] = serde_json::json!(r3(p["x"].as_f64().unwrap_or(0.0) + dx));
                    p["y"] = serde_json::json!(r3(p["y"].as_f64().unwrap_or(0.0) + dy));
                }
            }
        }
    }
    fn delete_sel(&mut self) {
        let Some(s) = self.sel else { return };
        self.push_undo();
        let m = &mut self.model;
        match s {
            Sel::Room(i) => drop(m.rooms.remove(i)),
            Sel::Door(i) => drop(m.doors.remove(i)),
            Sel::Exit(i) => drop(m.exits.remove(i)),
            Sel::Link(i) => drop(m.links.remove(i)),
            Sel::Obstacle(i) => drop(m.obstacles.remove(i)),
            Sel::Person(i) => {
                if let Some(a) = m.extra.get_mut("people").and_then(|v| v.as_array_mut()) {
                    if i < a.len() {
                        a.remove(i);
                    }
                }
            }
        }
        self.sel = None;
    }
    pub(crate) fn run(&mut self, ctx: &egui::Context) {
        if self.view == View::Stadium {
            // Run on the sketch view builds the model from the sketch first when it has changed
            let has = !crate::stadium::sketch(self).stands.is_empty();
            if has && (self.stadium.dirty || self.model.rooms.is_empty()) {
                crate::stadium::build(self, ctx, false);
                self.engine = 1;
            }
            self.view = View::View3d;
        }
        if self.engine > 0 {
            let mode = if self.engine == 1 { "sfpe" } else { "steering" };
            match run::RunState::start(&self.model, mode) {
                Ok(rs) => {
                    let msg = format!(
                        "Running {} people with the {} engine…",
                        rs.sim.n,
                        if self.engine == 1 {
                            "SFPE agents"
                        } else {
                            "steering agents"
                        }
                    );
                    self.agents = Some(rs);
                    self.side = Side::Results;
                    self.say(ctx, msg);
                }
                Err(e) => self.say(ctx, e),
            }
            return;
        }
        self.agents = None;
        let r = hydraulic::run(&self.model);
        let mut msg = format!(
            "{} people out in {:.0} s ({:.1} min) by the SFPE hydraulic method.",
            r.out.round(),
            r.time,
            r.time / 60.0
        );
        if let Some(c) = r.caution {
            msg = format!("{msg} {c}");
        }
        self.result = Some(r);
        self.side = Side::Results;
        self.say(ctx, msg);
    }
    fn open_text(&mut self, ctx: &egui::Context, text: &str, name: &str) {
        match Model::from_json(text) {
            Ok(m) => {
                self.push_undo();
                self.model = m;
                self.name = name.into();
                self.engine = if self.model.params.mode == "sfpe" {
                    1
                } else {
                    2
                };
                self.agents = None;
                self.result = None;
                self.floor = 0;
                self.sel = None;
                self.cam.fitted = false;
                self.say(ctx, format!("Opened {name}."));
            }
            Err(e) => self.say(ctx, e),
        }
    }
    fn save(&mut self, ctx: &egui::Context) {
        let text = self.model.to_project_json(&self.name);
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("SketchEvacuation project", &["json"])
                .set_file_name(format!("{}.json", self.name))
                .save_file()
            {
                match std::fs::write(&p, text) {
                    Ok(_) => self.say(ctx, format!("Saved {}.", p.display())),
                    Err(e) => self.say(ctx, format!("Could not save: {e}")),
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::app::web_download(&format!("{}.json", self.name), &text);
            self.say(ctx, "Saved (downloaded).");
        }
    }
    fn open(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("SketchEvacuation project", &["json"])
                .pick_file()
            {
                match std::fs::read_to_string(&p) {
                    Ok(t) => {
                        let n = p
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        self.open_text(ctx, &t, &n)
                    }
                    Err(e) => self.say(ctx, format!("Could not read: {e}")),
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.say(
            ctx,
            "Drop a saved project (.json) onto the window to open it.",
        );
    }

    fn menus(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        egui::menu::bar(ui, |ui| {
            brand_mark(ui, 22.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Sketch").strong());
                let green = if ui.visuals().dark_mode {
                    Color32::from_rgb(0x37, 0xC4, 0x80)
                } else {
                    Color32::from_rgb(0x0A, 0x8A, 0x4C)
                };
                ui.label(RichText::new("Evacuation").strong().color(green));
            });
            ui.menu_button("File", |ui| {
                if ui.button("New (empty)").clicked() {
                    self.push_undo();
                    let keep = (self.model.profiles.clone(), self.model.params.clone());
                    self.model = Model {
                        floors: vec![es_core::Floor {
                            id: "f1".into(),
                            name: "Ground".into(),
                            z: 0.0,
                            h: 3.0,
                            extra: Map::new(),
                        }],
                        profiles: keep.0,
                        params: keep.1,
                        ..Default::default()
                    };
                    self.floor = 0;
                    self.cam.fitted = false;
                    ui.close_menu();
                }
                if ui.button("Open…").clicked() {
                    self.open(ctx);
                    ui.close_menu();
                }
                if ui.button("Save…").clicked() {
                    self.save(ctx);
                    ui.close_menu();
                }
                #[cfg(not(target_arch = "wasm32"))]
                if ui.button("Import an IFC model (Revit)…").on_hover_text("Replace the building with the storeys, rooms, doors and stairs of an IFC file. In Revit: File > Export > IFC, with rooms included.").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("IFC model", &["ifc"]).pick_file() {
                        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).to_string();
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let msg = crate::setup::import_ifc(self, &text, &name);
                        self.toast = Some((msg, ctx.input(|i| i.time) + 8.0));
                    }
                    ui.close_menu();
                }
                #[cfg(not(target_arch = "wasm32"))]
                if ui.button("Import a DXF drawing…").on_hover_text("Place a CAD floor plan on this floor, to trace or to turn its closed shapes into rooms. Save DWG files as DXF first.").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("DXF drawing", &["dxf"]).pick_file() {
                        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).to_string();
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let msg = crate::setup::import_dxf(self, &text, &name);
                        self.toast = Some((msg, ctx.input(|i| i.time) + 8.0));
                    }
                    ui.close_menu();
                }
                if ui.button("Load the sample building").clicked() {
                    self.open_text(ctx, SAMPLE, "Sample building");
                    ui.close_menu();
                }
                if ui.button("Load the stadium example").on_hover_text("10,000 seats in two facing stands with 20 wheelchair spaces and 20 companion seats. It replaces the model (Undo brings it back).").clicked() {
                    crate::stadium::load_generated_example(self, ctx);
                    ui.close_menu();
                }
            });
            ui.menu_button("Model", |ui| {
                if ui.button("Verification…").on_hover_text("Check this computer's engine against the web engine on 25 built-in projects").clicked() {
                    self.verify.open = true;
                    ui.close_menu();
                }
                if ui.button("High-rise quick setup…").clicked() {
                    self.show_highrise = true;
                    ui.close_menu();
                }
                if ui.button("Stadium setup…").on_hover_text("The seating schedule, and a whole stadium from a capacity, a number of stands and the seats between aisles").clicked() {
                    self.stadium.show_gen = true;
                    ui.close_menu();
                }
                if ui.button("Stadium sketch").on_hover_text("Draw a field and stands, then build the model from them").clicked() {
                    self.view = View::Stadium;
                    ui.close_menu();
                }
                if ui.button("Widths of exits and stairs").clicked() {
                    self.side = Side::Widths;
                    ui.close_menu();
                }
                if ui.button("Add a floor above").clicked() {
                    self.push_undo();
                    let top = self.model.floors.last().cloned().unwrap_or_default();
                    let n = self.model.floors.len();
                    self.model.floors.push(es_core::Floor {
                        id: format!("f{}", n + 1),
                        name: format!("Level {n}"),
                        z: top.z + top.h + 0.5,
                        h: top.h,
                        extra: Map::new(),
                    });
                    ui.close_menu();
                }
                if ui.button("Copy this floor up").clicked() {
                    self.copy_floor_up();
                    ui.close_menu();
                }
            });
            ui.separator();
            ui.label("Engine");
            egui::ComboBox::from_id_salt("engine")
                .selected_text(es_engines::ENGINES[self.engine].name)
                .show_ui(ui, |ui| {
                    for (k, e) in es_engines::ENGINES.iter().enumerate() {
                        if ui
                            .add_enabled(
                                e.ready,
                                egui::SelectableLabel::new(self.engine == k, e.name),
                            )
                            .on_hover_text(e.note)
                            .clicked()
                        {
                            self.engine = k;
                        }
                    }
                });
            if ui
                .add(
                    egui::Button::new(RichText::new("  Run  ").strong().color(Color32::WHITE))
                        .fill(Color32::from_rgb(20, 130, 70)),
                )
                .clicked()
            {
                self.run(ctx);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.redo.is_empty(), egui::Button::new("Redo"))
                    .clicked()
                {
                    self.redo_once();
                }
                if ui
                    .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo"))
                    .clicked()
                {
                    self.undo_once();
                }
                ui.label(RichText::new(&self.name).monospace().weak());
            });
        });
    }
    pub(crate) fn undo_once(&mut self) {
        if let Some(m) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.model, m));
            self.sel = None;
            self.floor = self.floor.min(self.model.floors.len() - 1);
        }
    }
    fn redo_once(&mut self) {
        if let Some(m) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.model, m));
            self.sel = None;
            self.floor = self.floor.min(self.model.floors.len() - 1);
        }
    }
    fn copy_floor_up(&mut self) {
        self.push_undo();
        let src = self.fid();
        let base = self.model.floors[self.floor].clone();
        let n = self.model.floors.len();
        let f = es_core::Floor {
            id: format!("f{}x{}", n + 1, self.undo.len()),
            name: format!("Level {n}"),
            z: base.z + base.h + 0.5,
            h: base.h,
            extra: Map::new(),
        };
        let fid = f.id.clone();
        self.model.floors.insert(self.floor + 1, f);
        let k = self.undo.len();
        let rooms: Vec<Room> = self
            .model
            .rooms
            .iter()
            .filter(|r| r.floor == src)
            .cloned()
            .collect();
        for (i, mut r) in rooms.into_iter().enumerate() {
            r.id = format!("{}c{k}_{i}", r.id);
            r.floor = fid.clone();
            self.model.rooms.push(r);
        }
        let doors: Vec<Opening> = self
            .model
            .doors
            .iter()
            .filter(|r| r.floor == src)
            .cloned()
            .collect();
        for (i, mut d) in doors.into_iter().enumerate() {
            d.id = format!("{}c{k}_{i}", d.id);
            d.floor = fid.clone();
            self.model.doors.push(d);
        }
        let obs: Vec<Obstacle> = self
            .model
            .obstacles
            .iter()
            .filter(|r| r.floor == src)
            .cloned()
            .collect();
        for (i, mut o) in obs.into_iter().enumerate() {
            o.id = format!("{}c{k}_{i}", o.id);
            o.floor = fid.clone();
            self.model.obstacles.push(o);
        }
        self.model
            .floors
            .sort_by(|a, b| a.z.partial_cmp(&b.z).unwrap());
        self.floor = self.model.floor_index(&fid).unwrap_or(0);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.view, View::Plan, "2D plan");
            ui.selectable_value(&mut self.view, View::View3d, "3D");
            ui.selectable_value(&mut self.view, View::Stadium, "Stadium sketch")
                .on_hover_text("Draw a field and stands; build them into rooms, aisles, seat rows and exits.");
            ui.separator();
            if self.view == View::Plan {
                for (t, n, k) in [
                    (Tool::Select, "Select", "V"),
                    (Tool::Room, "Room", "R"),
                    (Tool::Door, "Door", "D"),
                    (Tool::Exit, "Exit", "E"),
                    (Tool::Stair, "Stair", "S"),
                    (Tool::Obstruction, "Obstruction", "B"),
                    (Tool::Furniture, "Furniture", "F"),
                    (Tool::Wall, "Wall", "W"),
                    (Tool::People, "People", "P"),
                ] {
                    if ui
                        .selectable_label(self.tool == t, n)
                        .on_hover_text(format!("Shortcut {k}"))
                        .clicked()
                    {
                        self.tool = t;
                        self.draft.clear();
                    }
                }
                ui.separator();
            }
            if self.view == View::Stadium {
                for (t, n, k, tip) in crate::stadium::TOOLS {
                    if ui
                        .selectable_label(self.stadium.tool == t, n)
                        .on_hover_text(format!("{tip} (shortcut {k})"))
                        .clicked()
                    {
                        self.stadium.tool = t;
                        self.stadium.pending = None;
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.stadium.ortho, "Ortho").on_hover_text("Keep new lines level or upright (F8; Shift does it for one line)");
                ui.checkbox(&mut self.stadium.snap, "Snap").on_hover_text("Snap to the 0.5 m grid (F9). Field corners, field edges and the ends of stands always snap.");
                ui.checkbox(&mut self.labels, "Labels");
                if ui.button("Fit").clicked() {
                    self.stadium.cam.fitted = false;
                }
                return;
            }
            let names: Vec<String> = self
                .model
                .floors
                .iter()
                .map(|f| format!("{} · RL {:.2}", f.name, f.z))
                .collect();
            egui::ComboBox::from_id_salt("floor")
                .selected_text(names[self.floor].clone())
                .show_ui(ui, |ui| {
                    for (i, n) in names.iter().enumerate() {
                        if ui.selectable_label(i == self.floor, n).clicked() {
                            self.floor = i;
                            self.sel = None;
                            self.draft.clear();
                        }
                    }
                });
            ui.checkbox(&mut self.labels, "Labels");
            if ui.button("Fit").clicked() {
                self.cam.fitted = false;
            }
        });
        // tool options line (fixed height so the canvas does not jump)
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            if self.view == View::Stadium {
                let tip = crate::stadium::TOOLS.iter().find(|t| t.0 == self.stadium.tool).map(|t| t.3).unwrap_or("");
                ui.label(RichText::new(tip).weak());
                return;
            }
            match self.tool {
                Tool::Furniture if self.view == View::Plan => {
                    egui::ComboBox::from_id_salt("furn").selected_text(FURN[self.furn].1).show_ui(ui, |ui| {
                        for (i, f) in FURN.iter().enumerate().filter(|(_, f)| f.0 != "wall") {
                            ui.selectable_value(&mut self.furn, i, f.1);
                        }
                    });
                    ui.checkbox(&mut self.furn_rot, "Turned 90°");
                    ui.label(RichText::new("Click to place. People walk around it.").weak());
                }
                Tool::Wall => {
                    ui.add(egui::DragValue::new(&mut self.wall_t).range(0.05..=2.0).speed(0.01).prefix("Thickness ").suffix(" m"));
                    ui.label(RichText::new("Click the ends; it carries on from the last end. Esc stops.").weak());
                }
                Tool::Stair => {
                    ui.add(egui::DragValue::new(&mut self.stair_w).range(0.6..=6.0).speed(0.01).prefix("Width ").suffix(" m"));
                    ui.label(RichText::new("Click the foot, then the head. It reaches the floor above.").weak());
                }
                Tool::Room | Tool::Obstruction => {
                    ui.label(RichText::new("Click the corners; click the first corner, press Enter or right-click to finish.").weak());
                }
                Tool::People if self.view == View::Plan => {
                    if !self.model.profiles.iter().any(|q| q.id == self.ppl_prof) {
                        self.ppl_prof = self.model.profiles.first().map(|q| q.id.clone()).unwrap_or_default();
                    }
                    let cur = self.model.profiles.iter().find(|q| q.id == self.ppl_prof).map(|q| q.name.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt("ppl_prof").selected_text(cur).show_ui(ui, |ui| {
                        for q in &self.model.profiles {
                            ui.selectable_value(&mut self.ppl_prof, q.id.clone(), &q.name);
                        }
                    });
                    ui.add(egui::DragValue::new(&mut self.ppl_n).range(1..=2000).prefix("How many "));
                    ui.add(egui::DragValue::new(&mut self.ppl_gap).range(0.4..=5.0).speed(0.05).prefix("Spacing ").suffix(" m"));
                    ui.label(RichText::new("Click inside a room. They are added to the room's own count.").weak());
                }
                Tool::Door | Tool::Exit => {
                    ui.label(RichText::new("Click both ends of the opening on a room edge.").weak());
                }
                _ => {
                    ui.label(RichText::new(if self.view == View::Plan { "Click to pick; drag a picked item to move it; drag empty space to pan; wheel to zoom." } else { "" }).weak());
                }
            }
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.sel else {
            ui.heading("Properties");
            ui.label("Nothing selected. Pick something on the plan.");
            ui.separator();
            let placed = es_core::people::list(&self.model).len();
            let (_, lost) = es_core::people::counts(&self.model);
            let total: u32 =
                self.model.rooms.iter().map(loads::room_load).sum::<u32>() + (placed - lost) as u32;
            ui.label(format!(
                "{} floors · {} rooms · {} people",
                self.model.floors.len(),
                self.model.rooms.len(),
                total
            ));
            ui.label(format!(
                "{} doors · {} exits · {} stairs · {} obstructions",
                self.model.doors.len(),
                self.model.exits.len(),
                self.model.links.len(),
                self.model.obstacles.len()
            ));
            if placed > 0 {
                ui.separator();
                ui.label(format!("{placed} people placed one by one (People tool), on top of the rooms' own counts."));
                if lost > 0 {
                    ui.colored_label(Color32::from_rgb(180, 60, 30), format!("{lost} of them stand outside every room and are left out of a run. Move them into a room."));
                }
                if ui.button("Remove all placed people").clicked() {
                    self.push_undo();
                    self.model
                        .extra
                        .insert("people".into(), serde_json::json!([]));
                }
            }
            return;
        };
        let mut changed = false;
        let before = self.model.clone();
        match s {
            Sel::Room(i) => {
                ui.heading("Room");
                let r = &mut self.model.rooms[i];
                ui.horizontal(|ui| {
                    ui.label("Name");
                    changed |= ui.text_edit_singleline(&mut r.name).changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Use");
                    changed |= ui.text_edit_singleline(&mut r.usage).changed();
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut r.factor)
                            .range(0.0..=1000.0)
                            .speed(0.1)
                            .prefix("Area per person ")
                            .suffix(" m²"),
                    )
                    .changed();
                let mut fixed = r.over_ride.is_some();
                if ui.checkbox(&mut fixed, "Fixed number of people").changed() {
                    r.over_ride = if fixed {
                        Some(loads::room_load(r) as f64)
                    } else {
                        None
                    };
                    changed = true;
                }
                if let Some(v) = r.over_ride.as_mut() {
                    changed |= ui
                        .add(
                            egui::DragValue::new(v)
                                .range(0.0..=100000.0)
                                .prefix("People "),
                        )
                        .changed();
                }
                ui.label(format!(
                    "{:.1} m² · {} people",
                    geom::area(&r.pts),
                    loads::room_load(r)
                ));
                let profs = self.model.profiles.clone();
                let r = &mut self.model.rooms[i];
                changed |= crate::setup::room_people(r, &profs, ui);
                changed |= crate::setup::arrivals(r, &profs, ui);
            }
            Sel::Door(i) | Sel::Exit(i) => {
                let is_exit = matches!(s, Sel::Exit(_));
                ui.heading(if is_exit { "Exit" } else { "Door" });
                let door_profs: Vec<(String, String)> = self
                    .model
                    .profiles
                    .iter()
                    .map(|p| (p.id.clone(), p.name.clone()))
                    .collect();
                let o = if is_exit {
                    &mut self.model.exits[i]
                } else {
                    &mut self.model.doors[i]
                };
                if is_exit {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        changed |= ui.text_edit_singleline(&mut o.name).changed();
                    });
                }
                let mut w = geom::len(o.a, o.b);
                if ui
                    .add(
                        egui::DragValue::new(&mut w)
                            .range(0.3..=20.0)
                            .speed(0.01)
                            .prefix("Clear width ")
                            .suffix(" m"),
                    )
                    .changed()
                {
                    set_width(o, w);
                    changed = true;
                }
                let eff = (w - 2.0 * self.model.params.boundary).max(0.2);
                ui.label(format!(
                    "Passes up to {:.2} people/s (effective width {:.2} m)",
                    self.model.params.flow * eff,
                    eff
                ));
                changed |= crate::setup::sched(ui, &mut o.extra, is_exit);
                if !is_exit {
                    changed |= crate::setup::accept(ui, &mut o.extra, &door_profs);
                }
            }
            Sel::Link(i) => {
                ui.heading("Stair or ramp");
                let l = &mut self.model.links[i];
                ui.horizontal(|ui| {
                    ui.label("Name");
                    changed |= ui.text_edit_singleline(&mut l.name).changed();
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut l.width)
                            .range(0.4..=12.0)
                            .speed(0.01)
                            .prefix("Width ")
                            .suffix(" m"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut l.riser)
                            .range(0.05..=0.4)
                            .speed(0.001)
                            .prefix("Riser ")
                            .suffix(" m"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut l.tread)
                            .range(0.1..=0.6)
                            .speed(0.001)
                            .prefix("Going ")
                            .suffix(" m"),
                    )
                    .changed();
                ui.label(format!(
                    "Walks at {:.0}% of level speed",
                    es_core::sfpe::terrain_fraction(&l.kind, l.riser, l.tread) * 100.0
                ));
            }
            Sel::Obstacle(i) => {
                ui.heading("Obstruction");
                let o = &mut self.model.obstacles[i];
                let cur = o.kind.clone().unwrap_or_default();
                egui::ComboBox::from_label("Kind")
                    .selected_text(
                        FURN.iter()
                            .find(|f| f.0 == cur)
                            .map(|f| f.1)
                            .unwrap_or("Obstruction"),
                    )
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(cur.is_empty(), "Obstruction").clicked() {
                            o.kind = None;
                            changed = true;
                        }
                        for f in FURN {
                            if ui.selectable_label(cur == f.0, f.1).clicked() {
                                o.kind = Some(f.0.into());
                                o.h = Some(f.4);
                                changed = true;
                            }
                        }
                    });
                let mut h = o.h.unwrap_or(1.0);
                if ui
                    .add(
                        egui::DragValue::new(&mut h)
                            .range(0.05..=30.0)
                            .speed(0.01)
                            .prefix("Height ")
                            .suffix(" m"),
                    )
                    .changed()
                {
                    o.h = Some(h);
                    changed = true;
                }
                if ui.button("Turn 90°").clicked() {
                    let c = geom::centroid(&o.pts);
                    o.pts = o
                        .pts
                        .iter()
                        .map(|p| [c[0] - (p[1] - c[1]), c[1] + (p[0] - c[0])])
                        .collect();
                    changed = true;
                }
                ui.label("People walk around it; the height and kind are for the 3D view.");
            }
            Sel::Person(i) => {
                ui.heading("Placed person");
                let profs: Vec<(String, String)> = self
                    .model
                    .profiles
                    .iter()
                    .map(|q| (q.id.clone(), q.name.clone()))
                    .collect();
                let here = es_core::people::list(&self.model).get(i).cloned();
                if let (Some((fl, x, y, cur)), Some(p)) = (
                    here,
                    self.model
                        .extra
                        .get_mut("people")
                        .and_then(|v| v.get_mut(i)),
                ) {
                    let mut pick = cur.clone();
                    egui::ComboBox::from_label("Profile")
                        .selected_text(
                            profs
                                .iter()
                                .find(|q| q.0 == cur)
                                .map(|q| q.1.clone())
                                .unwrap_or_default(),
                        )
                        .show_ui(ui, |ui| {
                            for q in &profs {
                                ui.selectable_value(&mut pick, q.0.clone(), &q.1);
                            }
                        });
                    if pick != cur {
                        p["profile"] = serde_json::json!(pick);
                        changed = true;
                    }
                    ui.label(format!("x {x:.2} m · y {y:.2} m"));
                    match es_core::people::room_at(&self.model, &fl, x, y) {
                        Some(ri) => ui.label(format!(
                            "In {}. Counted on top of the room's own load.",
                            self.model.rooms[ri].name
                        )),
                        None => ui.colored_label(
                            Color32::from_rgb(180, 60, 30),
                            "Outside every room: left out of a run. Move them into a room.",
                        ),
                    };
                }
            }
        }
        ui.separator();
        if ui.button("Delete").clicked() {
            self.delete_sel();
            return;
        }
        if changed {
            self.undo.push(before);
            self.redo.clear();
            self.result = None;
            self.agents = None;
        }
    }

    /// Minimum exit width for a target time (SFPE hand calculation), under the widths table.
    fn exit_need(&mut self, ui: &mut egui::Ui) {
        use es_engines::exit_need as en;
        ui.separator();
        ui.heading("Minimum exit width for a target time");
        ui.horizontal(|ui| {
            ui.label("Everyone out within");
            ui.add(
                egui::DragValue::new(&mut self.need_v)
                    .range(0.1..=100000.0)
                    .speed(0.1),
            );
            egui::ComboBox::from_id_salt("need_unit")
                .selected_text(if self.need_min { "minutes" } else { "seconds" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.need_min, true, "minutes");
                    ui.selectable_value(&mut self.need_min, false, "seconds");
                });
            for v in [2.5, 8.0] {
                if ui.button(format!("{v} min")).clicked() {
                    self.need_v = v;
                    self.need_min = true;
                }
            }
        });
        ui.checkbox(
            &mut self.need_discount,
            "Assume the widest exit is blocked (discount it)",
        );
        let t = self.need_v * if self.need_min { 60.0 } else { 1.0 };
        let sim = self.agents.as_ref().map(|a| &a.sim);
        let r = en::exit_need(&self.model, sim, t, self.need_discount);
        let caution = es_engines::seated::widths_caution(&self.model, &r, sim);
        if let Some(c) = caution {
            ui.colored_label(Color32::from_rgb(198, 40, 40), RichText::new(c).strong());
        }
        // the caution goes with the figures into the file
        let as_csv = |r: &en::Need| es_engines::seated::with_caution(caution, en::csv(r));
        let f2 = |x: f64| {
            if x.is_infinite() {
                "not possible".to_string()
            } else {
                format!("{x:.2} m")
            }
        };
        egui::Grid::new("need_kv").num_columns(2).show(ui, |ui| {
            for (a, b) in [
                (
                    "People",
                    format!(
                        "{} ({})",
                        r.n,
                        if r.has_run {
                            "last run"
                        } else {
                            "occupant load"
                        }
                    ),
                ),
                ("Target", format!("{:.1} min ({:.0} s)", r.t / 60.0, r.t)),
                ("Total effective exit width needed", f2(r.need_eff)),
                (
                    "Total effective exit width provided",
                    format!(
                        "{} over {} exit{}{}",
                        f2(r.provided),
                        r.exits,
                        if r.exits > 1 { "s" } else { "" },
                        if r.discount { " (widest left out)" } else { "" }
                    ),
                ),
                (
                    "As clear width, shared over those exits",
                    if r.exits > 0 {
                        format!("{} each", f2(r.need_eff / r.exits as f64 + 2.0 * r.bl))
                    } else {
                        "no exits".into()
                    },
                ),
            ] {
                ui.label(a);
                ui.strong(b);
                ui.end_row();
            }
        });
        let bad = Color32::from_rgb(198, 40, 40);
        if r.provided + 1e-9 >= r.need_eff {
            ui.colored_label(
                Color32::from_rgb(20, 120, 60),
                "The exits are wide enough in total for this target.",
            );
        } else {
            ui.colored_label(bad, format!("The exits are too narrow in total for this target: {:.2} m more effective width is needed.", r.need_eff - r.provided));
        }
        if r.has_run {
            egui::Grid::new("need_rows")
                .num_columns(7)
                .striped(true)
                .show(ui, |ui| {
                    for h in [
                        "",
                        "Name",
                        "Width now",
                        "People",
                        "Last through",
                        "Minimum width",
                        "",
                    ] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for q in &r.rows {
                        let used = q.n.unwrap_or(0) > 0;
                        ui.label(q.kind);
                        ui.label(&q.name);
                        ui.label(format!("{:.2} m", q.w));
                        ui.label(q.n.map(|n| n.to_string()).unwrap_or_default());
                        ui.label(if used {
                            format!("{:.0} s", q.last.unwrap_or(0.0))
                        } else {
                            "-".into()
                        });
                        ui.label(if used {
                            q.need.map(f2).unwrap_or_default()
                        } else {
                            "-".into()
                        });
                        let v = en::verdict(q, r.t);
                        if v == "OK" || v.is_empty() {
                            ui.label(v);
                        } else {
                            // short on screen so the table fits the panel; the CSV carries the full wording
                            ui.colored_label(
                                bad,
                                if v == "Too narrow" { v } else { "Late in run" },
                            )
                            .on_hover_text(v);
                        }
                        ui.end_row();
                    }
                });
            let t_run = sim.map(|s| s.summary().time).unwrap_or(0.0);
            if t_run > r.t {
                ui.colored_label(bad, format!("The last run took {:.1} min, longer than the target. Width alone does not fix that where a row says \"late in the run\": people reach that opening late (walking distance, pre-movement time, or a queue upstream such as a stair or an inner door).", t_run / 60.0));
            }
            ui.label(RichText::new("Each row uses the people who went that way in the last run and the time left after the first of them arrived. Stairs use the SFPE flow for their riser and going.").weak());
        } else {
            ui.label(RichText::new("Run the SFPE agents or Steering agents engine to add a row for each exit and stair, using the people who actually go that way.").weak());
        }
        ui.label(RichText::new(format!("Method: SFPE hand calculation. Effective width = people ÷ (flow × time), flow {:.2} people/s per metre (run settings); clear width = effective width + {:.2} m each side. It covers flow through the openings only: add pre-movement time and walking time when you compare with the time available, and check the minimum widths your building code sets.", r.flow, r.bl)).weak());
        #[cfg(not(target_arch = "wasm32"))]
        if ui.button("Save this table as CSV").clicked() {
            if let Some(p) = rfd::FileDialog::new()
                .set_file_name("sketchevacuation-exit-widths.csv")
                .add_filter("CSV", &["csv"])
                .save_file()
            {
                let _ = std::fs::write(p, as_csv(&r));
            }
        }
        #[cfg(target_arch = "wasm32")]
        if ui.button("Save this table as CSV").clicked() {
            web_download("sketchevacuation-exit-widths.csv", &as_csv(&r));
        }
    }

    fn widths(&mut self, ui: &mut egui::Ui) {
        ui.heading("Widths of exits and stairs");
        ui.label("Type a width to change it. Doors and exits keep their middle point; stairs keep their centre line.");
        ui.horizontal(|ui| {
            for (i, n) in ["Exits", "Doors", "Stairs and ramps"].iter().enumerate() {
                ui.selectable_value(&mut self.widths_kind, i, *n);
            }
        });
        let mut all = ui.data_mut(|d| *d.get_temp_mut_or(egui::Id::new("allw"), 1.0f64));
        let mut apply = false;
        ui.horizontal(|ui| {
            ui.label("Set all to");
            ui.add(
                egui::DragValue::new(&mut all)
                    .range(0.3..=20.0)
                    .speed(0.01)
                    .suffix(" m"),
            );
            apply = ui.button("Apply").clicked();
        });
        ui.data_mut(|d| d.insert_temp(egui::Id::new("allw"), all));
        if apply {
            self.push_undo();
            match self.widths_kind {
                0 => self.model.exits.iter_mut().for_each(|o| set_width(o, all)),
                1 => self.model.doors.iter_mut().for_each(|o| set_width(o, all)),
                _ => self.model.links.iter_mut().for_each(|l| l.width = all),
            }
        }
        let before = self.model.clone();
        let mut changed = false;
        let floors: Vec<String> = self.model.floors.iter().map(|f| f.name.clone()).collect();
        let fname = |m: &Model, id: &str| {
            m.floor_index(id)
                .map(|i| floors[i].clone())
                .unwrap_or_default()
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("widths")
                .striped(true)
                .num_columns(3)
                .show(ui, |ui| match self.widths_kind {
                    0 | 1 => {
                        let n = if self.widths_kind == 0 {
                            self.model.exits.len()
                        } else {
                            self.model.doors.len()
                        };
                        for i in 0..n.min(800) {
                            let fl = {
                                let m = &self.model;
                                let o = if self.widths_kind == 0 {
                                    &m.exits[i]
                                } else {
                                    &m.doors[i]
                                };
                                fname(m, &o.floor)
                            };
                            let o = if self.widths_kind == 0 {
                                &mut self.model.exits[i]
                            } else {
                                &mut self.model.doors[i]
                            };
                            ui.label(if o.name.is_empty() {
                                format!("Door {}", i + 1)
                            } else {
                                o.name.clone()
                            });
                            ui.label(RichText::new(fl).weak());
                            let mut w = geom::len(o.a, o.b);
                            if ui
                                .add(
                                    egui::DragValue::new(&mut w)
                                        .range(0.3..=20.0)
                                        .speed(0.01)
                                        .suffix(" m"),
                                )
                                .changed()
                            {
                                set_width(o, w);
                                changed = true;
                            }
                            ui.end_row();
                        }
                    }
                    _ => {
                        for i in 0..self.model.links.len().min(800) {
                            let fl = format!(
                                "{} → {}",
                                fname(&self.model, &self.model.links[i].floor_a),
                                fname(&self.model, &self.model.links[i].floor_b)
                            );
                            let l = &mut self.model.links[i];
                            ui.label(l.name.clone());
                            ui.label(RichText::new(fl).weak());
                            changed |= ui
                                .add(
                                    egui::DragValue::new(&mut l.width)
                                        .range(0.4..=12.0)
                                        .speed(0.01)
                                        .suffix(" m"),
                                )
                                .changed();
                            ui.end_row();
                        }
                    }
                });
        });
        if changed {
            self.undo.push(before);
            self.redo.clear();
            self.result = None;
            self.agents = None;
        }
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        ui.heading("Results");
        if let Some(rs) = &self.agents {
            run::results(rs, ui);
            return;
        }
        let Some(r) = &self.result else {
            ui.label("Press Run.");
            return;
        };
        ui.label(
            RichText::new(format!("{:.1} s", r.time))
                .size(30.0)
                .monospace(),
        );
        if let Some(c) = r.caution {
            ui.label(
                RichText::new(c)
                    .strong()
                    .color(Color32::from_rgb(198, 40, 40)),
            );
        }
        ui.label(format!(
            "{:.0} of {} people out · {:.1} min · walking alone {:.0} s",
            r.out,
            r.people,
            r.time / 60.0,
            r.walk_time
        ));
        ui.label(RichText::new("SFPE hydraulic (hand calculation): shortest routes, reference speed, queues at each opening at the SFPE maximum flow.").weak());
        // curve
        let (resp, p) = ui.allocate_painter(
            egui::vec2(ui.available_width(), 140.0),
            egui::Sense::hover(),
        );
        let rr = resp.rect.shrink(6.0);
        p.rect_stroke(rr, 2.0, egui::Stroke::new(1.0_f32, Color32::from_gray(200)));
        let tmax = r.time.max(1.0) as f32;
        let n = r.people.max(1) as f32;
        let pts: Vec<egui::Pos2> = r
            .curve
            .iter()
            .map(|(t, o)| {
                egui::pos2(
                    rr.left() + *t as f32 / tmax * rr.width(),
                    rr.bottom() - *o as f32 / n * rr.height(),
                )
            })
            .collect();
        p.add(egui::Shape::line(
            pts,
            egui::Stroke::new(2.0_f32, Color32::from_rgb(30, 90, 180)),
        ));
        p.text(
            rr.left_top() + egui::vec2(4.0, 2.0),
            egui::Align2::LEFT_TOP,
            "People out over time",
            egui::FontId::proportional(11.0),
            Color32::from_gray(90),
        );
        for w in &r.warnings {
            ui.colored_label(Color32::from_rgb(180, 60, 30), w);
        }
        ui.separator();
        let mut os: Vec<_> = r.openings.iter().collect();
        os.sort_by(|a, b| b.max_queue.partial_cmp(&a.max_queue).unwrap());
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("res")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for h in ["Opening", "Width", "People", "Last out", "Longest queue"] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for o in os.iter().take(300) {
                        ui.label(&o.name);
                        ui.label(format!("{:.2} m", o.width));
                        ui.label(format!("{:.0}", o.people));
                        ui.label(format!("{:.0} s", o.last));
                        ui.label(format!("{:.0}", o.max_queue));
                        ui.end_row();
                    }
                });
        });
    }

    fn highrise_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_highrise;
        let mut build = false;
        egui::Window::new("High-rise quick setup").open(&mut open).resizable(false).show(ctx, |ui| {
            let o = &mut self.hr;
            egui::Grid::new("hr").num_columns(2).show(ui, |ui| {
                ui.label("Storeys (ground included)");
                ui.add(egui::DragValue::new(&mut o.storeys).range(1..=200));
                ui.end_row();
                ui.label("Floor to floor");
                ui.add(egui::DragValue::new(&mut o.h).range(2.4..=10.0).speed(0.01).suffix(" m"));
                ui.end_row();
                ui.label("Plate length × width");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut o.plate_l).range(4.0..=400.0).speed(0.1).suffix(" m"));
                    ui.add(egui::DragValue::new(&mut o.plate_w).range(4.0..=200.0).speed(0.1).suffix(" m"));
                });
                ui.end_row();
                ui.label("Area per person");
                ui.add(egui::DragValue::new(&mut o.factor).range(0.5..=100.0).speed(0.1).suffix(" m²"));
                ui.end_row();
                ui.label("Stair cores");
                egui::ComboBox::from_id_salt("cores").selected_text(match o.cores {
                    highrise::Cores::Single => "Single stair",
                    highrise::Cores::Twin => "Two stairs, one at each end",
                    highrise::Cores::Scissor => "Scissor stair (two in one core)",
                    highrise::Cores::None => "No cores",
                }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut o.cores, highrise::Cores::Single, "Single stair");
                    ui.selectable_value(&mut o.cores, highrise::Cores::Twin, "Two stairs, one at each end");
                    ui.selectable_value(&mut o.cores, highrise::Cores::Scissor, "Scissor stair (two in one core)");
                    ui.selectable_value(&mut o.cores, highrise::Cores::None, "No cores");
                });
                ui.end_row();
                ui.label("Stair width (each flight)");
                ui.add(egui::DragValue::new(&mut o.stair_w).range(0.6..=5.0).speed(0.01).suffix(" m"));
                ui.end_row();
                ui.label("Door into the stair");
                ui.add(egui::DragValue::new(&mut o.door_w).range(0.5..=3.0).speed(0.01).suffix(" m"));
                ui.end_row();
                ui.label("Final exit at the stair foot");
                ui.add(egui::DragValue::new(&mut o.exit_w).range(0.5..=5.0).speed(0.01).suffix(" m"));
                ui.end_row();
                ui.label("Riser / going");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut o.riser).range(0.1..=0.25).speed(0.001).suffix(" m"));
                    ui.add(egui::DragValue::new(&mut o.tread).range(0.2..=0.4).speed(0.001).suffix(" m"));
                });
                ui.end_row();
                ui.label("Ground entrance");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut o.main_exit, "");
                    ui.add_enabled(o.main_exit, egui::DragValue::new(&mut o.main_exit_w).range(0.5..=20.0).speed(0.01).suffix(" m"));
                });
                ui.end_row();
            });
            let k = highrise::core_size(o);
            let per = (o.plate_l * o.plate_w / o.factor - 1e-9).ceil();
            ui.label(format!("{per:.0} people per floor, {:.0} in all. Each core: {} risers of {:.0} mm per storey, {:.2} m run, core {:.2} × {:.2} m.", per * o.storeys as f64, k.risers, k.riser * 1000.0, k.run, k.length, k.depth));
            ui.label(RichText::new("Landings are taken as long as the stair is wide: check against the code that applies.").weak());
            build = ui.add(egui::Button::new(RichText::new("Build the building").strong())).clicked();
        });
        self.show_highrise = open;
        if build {
            let b = highrise::build(&self.hr, &self.model);
            self.push_undo();
            self.model = b.model;
            self.floor = 0;
            self.sel = None;
            self.cam.fitted = false;
            self.view = View::View3d;
            self.show_highrise = false;
            let msg = format!(
                "Built {} storeys. {}",
                self.hr.storeys,
                b.warnings.join(" ")
            );
            self.say(ctx, msg);
        }
    }
}

pub fn set_width(o: &mut Opening, w: f64) {
    let l = geom::len(o.a, o.b).max(1e-6);
    let c = geom::mid(o.a, o.b);
    let u = [(o.b[0] - o.a[0]) / l, (o.b[1] - o.a[1]) / l];
    o.a = [c[0] - u[0] * w / 2.0, c[1] - u[1] * w / 2.0];
    o.b = [c[0] + u[0] * w / 2.0, c[1] + u[1] * w / 2.0];
}

#[cfg(target_arch = "wasm32")]
pub fn web_download(name: &str, text: &str) {
    use wasm_bindgen::JsCast;
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(text));
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type("application/json");
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &bag) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    if let Ok(a) = doc.create_element("a") {
        if let Ok(a) = a.dyn_into::<web_sys::HtmlAnchorElement>() {
            a.set_href(&url);
            a.set_download(name);
            a.click();
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}

/// The SketchEvacuation mark (SE monogram: the S is an exit route ending in an arrow, the E is three floors),
/// painted from the same geometry as assets/sketchevacuation-mark.svg (64 × 64 units).
pub fn brand_mark(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let k = size / 64.0;
    let p = |x: f32, y: f32| rect.min + egui::vec2(x * k, y * k);
    let green = Color32::from_rgb(0x12, 0xA0, 0x5C);
    let ink = ui.visuals().strong_text_color();
    let w = 6.0 * k;
    // S: top bar, upper half circle (left), middle bar, lower half circle (right), bottom bar
    let mut s = vec![p(38.0, 13.0), p(22.0, 13.0)];
    for i in 1..=12 {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 12.0;
        s.push(p(22.0 + 8.5 * a.cos(), 21.5 - 8.5 * a.sin()));
    }
    s.push(p(30.0, 30.0));
    for i in 1..=12 {
        let a = std::f32::consts::FRAC_PI_2 - std::f32::consts::PI * i as f32 / 12.0;
        s.push(p(30.0 + 8.5 * a.cos(), 38.5 - 8.5 * a.sin()));
    }
    s.push(p(11.0, 47.0));
    let painter = ui.painter_at(rect.expand(2.0));
    let round = |pts: &[egui::Pos2], col: Color32| {
        painter.add(egui::Shape::line(pts.to_vec(), egui::Stroke::new(w, col)));
        for q in pts {
            painter.circle_filled(*q, w / 2.0, col);
        }
    };
    painter.add(egui::Shape::line(s.clone(), egui::Stroke::new(w, green)));
    painter.circle_filled(s[0], w / 2.0, green);
    painter.circle_filled(*s.last().unwrap(), w / 2.0, green);
    round(&[p(17.0, 41.0), p(11.0, 47.0), p(17.0, 53.0)], green);
    round(
        &[p(57.0, 13.0), p(45.0, 13.0), p(45.0, 51.0), p(57.0, 51.0)],
        ink,
    );
    round(&[p(45.0, 32.0), p(55.0, 32.0)], ink);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        crate::verify::window(self, ctx);
        crate::setup::ifc_window(self, ctx);
        // keyboard
        let typing = ctx.wants_keyboard_input();
        let stad = self.view == View::Stadium;
        if !typing {
            ctx.input(|i| {
                for (k, t) in [
                    (egui::Key::V, Tool::Select),
                    (egui::Key::R, Tool::Room),
                    (egui::Key::D, Tool::Door),
                    (egui::Key::E, Tool::Exit),
                    (egui::Key::S, Tool::Stair),
                    (egui::Key::B, Tool::Obstruction),
                    (egui::Key::F, Tool::Furniture),
                    (egui::Key::W, Tool::Wall),
                    (egui::Key::P, Tool::People),
                ] {
                    if !stad && i.key_pressed(k) && !i.modifiers.command {
                        self.tool = t;
                        self.draft.clear();
                    }
                }
            });
            if !stad
                && ctx.input(|i| {
                    i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
                })
            {
                self.delete_sel();
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
                self.undo_once();
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Y)) {
                self.redo_once();
            }
        }
        // a project dropped on the window
        let mut dropped = ctx.input(|i| i.raw.dropped_files.clone());
        // an IFC model dropped on the window
        if let Some(k) = dropped.iter().position(|f| {
            let n = match (&f.path, f.name.is_empty()) {
                (Some(p), true) => p.to_string_lossy().to_string(),
                _ => f.name.clone(),
            };
            n.to_lowercase().ends_with(".ifc")
        }) {
            let f = dropped.remove(k);
            let text = match (&f.bytes, &f.path) {
                (Some(b), _) => String::from_utf8_lossy(b).to_string(),
                (None, Some(p)) => {
                    String::from_utf8_lossy(&std::fs::read(p).unwrap_or_default()).to_string()
                }
                _ => String::new(),
            };
            let name = f
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(f.name.clone());
            let msg = crate::setup::import_ifc(self, &text, &name);
            self.toast = Some((msg, ctx.input(|i| i.time) + 8.0));
        }
        // a DXF drawing dropped on the window
        if let Some(k) = dropped.iter().position(|f| {
            let n = if f.name.is_empty() {
                f.path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default()
            } else {
                f.name.clone()
            };
            n.to_lowercase().ends_with(".dxf")
        }) {
            let f = dropped.remove(k);
            let text = match (&f.bytes, &f.path) {
                (Some(b), _) => String::from_utf8_lossy(b).to_string(),
                (None, Some(p)) => {
                    String::from_utf8_lossy(&std::fs::read(p).unwrap_or_default()).to_string()
                }
                _ => String::new(),
            };
            let name = f
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(f.name.clone());
            let msg = crate::setup::import_dxf(self, &text, &name);
            self.toast = Some((msg, ctx.input(|i| i.time) + 8.0));
        }
        let read = |f: &egui::DroppedFile| -> String {
            if let Some(b) = &f.bytes {
                String::from_utf8_lossy(b).to_string()
            } else if let Some(p) = &f.path {
                std::fs::read_to_string(p).unwrap_or_default()
            } else {
                String::new()
            }
        };
        let fname = |f: &egui::DroppedFile| -> String {
            if !f.name.is_empty() {
                f.name.clone()
            } else {
                f.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            }
        };
        // an FDS run dropped as a pair (.fds and _devc.csv): read it as smoke
        let fds = dropped
            .iter()
            .position(|f| fname(f).to_lowercase().ends_with(".fds"));
        let csv = dropped
            .iter()
            .position(|f| fname(f).to_lowercase().ends_with(".csv"));
        if let (Some(a), Some(b)) = (fds, csv) {
            let (fa, fb) = (dropped[a].clone(), dropped[b].clone());
            self.push_undo();
            match crate::setup::smoke_from_files(
                &mut self.model,
                &fname(&fa),
                &read(&fa),
                &read(&fb),
            ) {
                Ok(n) => self.say(ctx, format!("{n} smoke devices read from {}.", fname(&fa))),
                Err(e) => self.say(ctx, e),
            }
            dropped.retain(|f| {
                !fname(f).to_lowercase().ends_with(".fds")
                    && !fname(f).to_lowercase().ends_with(".csv")
            });
        }
        for f in dropped {
            let text = if let Some(b) = &f.bytes {
                String::from_utf8_lossy(b).to_string()
            } else if let Some(p) = &f.path {
                std::fs::read_to_string(p).unwrap_or_default()
            } else {
                String::new()
            };
            let name = f.name.trim_end_matches(".json").to_string();
            self.open_text(ctx, &text, if name.is_empty() { "Project" } else { &name });
        }

        egui::TopBottomPanel::top("menu").show(ctx, |ui| self.menus(ctx, ui));
        egui::TopBottomPanel::top("tools").show(ctx, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "x {:.2}  y {:.2} m",
                        self.cursor[0], self.cursor[1]
                    ))
                    .monospace(),
                );
                if let Some((t, until)) = &self.toast {
                    if ctx.input(|i| i.time) < *until {
                        ui.separator();
                        ui.label(RichText::new(t).strong());
                    }
                }
            });
        });
        egui::SidePanel::right("side")
            .default_width(360.0)
            .max_width(520.0)
            .show(ctx, |ui| {
                if self.view == View::Stadium {
                    crate::stadium::panel(self, ui);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.side, Side::Props, "Properties");
                    ui.selectable_value(&mut self.side, Side::Setup, "Set-up");
                    ui.selectable_value(&mut self.side, Side::Widths, "Widths");
                    ui.selectable_value(&mut self.side, Side::Results, "Results");
                });
                ui.separator();
                match self.side {
                    Side::Props => self.properties(ui),
                    Side::Setup => crate::setup::ui(self, ui),
                    Side::Widths => {
                        self.widths(ui);
                        self.exit_need(ui);
                    }
                    Side::Results => self.results(ui),
                }
            });
        if self.show_highrise {
            self.highrise_window(ctx);
        }
        if self.stadium.show_gen {
            crate::stadium::gen_window(self, ctx);
        }
        if self.repeats.tick() {
            ctx.request_repaint();
        }
        if let Some(rs) = &mut self.agents {
            let dt = ctx.input(|i| i.stable_dt) as f64;
            if rs.tick(dt.min(0.1)) {
                ctx.request_repaint();
            }
            egui::TopBottomPanel::bottom("timeline").show(ctx, |ui| run::timeline(rs, ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| match self.view {
                View::Plan => plan::ui(self, ui),
                View::Stadium => crate::stadium::canvas(self, ui),
                View::View3d => {
                    if self.view == View::View3d {
                        egui::Frame::none()
                            .fill(ui.visuals().panel_fill)
                            .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.add(
                                        egui::Slider::new(&mut self.cam3.explode, 0.0..=8.0)
                                            .text("Pull floors apart"),
                                    );
                                    ui.add(
                                        egui::Slider::new(&mut self.cam3.walls, 0.0..=3.5)
                                            .text("Wall height"),
                                    );
                                    ui.checkbox(
                                        &mut self.cam3.furniture_shapes,
                                        "Furniture as 3D shapes",
                                    );
                                    ui.separator();
                                    ui.label("People");
                                    ui.selectable_value(&mut self.cam3.figures, true, "Figures")
                                        .on_hover_text("People as figures by their profile's 3D figure (walkers, wheelchair users, beds). Zoom in: people too small to read, and any beyond 1,500, are dots. Visual only.");
                                    ui.selectable_value(&mut self.cam3.figures, false, "Dots");
                                })
                            });
                    }
                    view3d::ui(self, ui)
                }
            });
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, u)| ctx.input(|i| i.time) < *u)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Run a few frames of the real UI headless: no panics, the sample loads, Run gives a result.
    #[test]
    fn headless_frames() {
        let ctx = egui::Context::default();
        let mut app = App::with_model(Model::from_json(SAMPLE).unwrap(), "Sample");
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 880.0),
            )),
            ..Default::default()
        };
        for frame in 0..6 {
            if frame == 3 {
                app.view = View::View3d;
            }
            let _ = ctx.run(input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| plan::ui(&mut app, ui));
            });
            input.time = Some(frame as f64 * 0.1);
        }
        let _ = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view3d::ui(&mut app, ui));
        });
        app.engine = 0;
        app.run(&ctx);
        assert!(app.result.as_ref().unwrap().out > 400.0);
        // agent engines: start an SFPE run, step it through the app loop to the end, then play back
        app.engine = 1;
        app.run(&ctx);
        let rs = app.agents.as_mut().expect("agents run");
        while rs.running {
            rs.tick(0.016);
        }
        assert_eq!(rs.sim.out, rs.sim.n);
        assert!((rs.sim.summary().time - 172.7).abs() < 0.05);
        rs.play_t = 60.0;
        assert!(!rs.dots().is_empty());
        let _ = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| plan::ui(&mut app, ui));
        });
        // high-rise quick setup through the app
        app.hr.storeys = 8;
        let b = highrise::build(&app.hr, &app.model);
        assert_eq!(b.model.floors.len(), 8);
    }
    /// Every word a panel draws.
    fn words(panel: impl Fn(&mut egui::Ui)) -> String {
        fn walk(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 2000.0),
            )),
            ..Default::default()
        };
        let panel = std::cell::RefCell::new(panel);
        let out = egui::Context::default().run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| panel.borrow_mut()(ui));
        });
        let mut t = String::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut t));
        t
    }
    /// The hand calculation of a stadium: the caution is in the results panel straight after the time, in the message,
    /// and on the exit-width report before a run. A building with no seats shows none of it.
    #[test]
    fn the_hand_calculation_of_a_stadium_says_it_leaves_the_seats_out() {
        use es_engines::seated::{HAND_LEAVES_SEATS_OUT, WIDTHS_LEAVE_SEATS_OUT};
        let ctx = egui::Context::default();
        for (text, seats) in [
            (
                include_str!("../../engines/tests/data/stadium/sketch_small_run.json"),
                true,
            ),
            (SAMPLE, false),
        ] {
            let mut app = App::with_model(Model::from_json(text).unwrap(), "x");
            app.engine = 0;
            app.run(&ctx);
            assert_eq!(
                app.toast
                    .as_ref()
                    .unwrap()
                    .0
                    .contains(HAND_LEAVES_SEATS_OUT),
                seats
            );
            let time = format!("{:.1} s\n", app.result.as_ref().unwrap().time);
            let app = std::cell::RefCell::new(app);
            let shown = words(|ui| app.borrow_mut().results(ui));
            assert!(shown.contains(&time), "{shown}");
            assert_eq!(
                shown.contains(&format!("{time}{HAND_LEAVES_SEATS_OUT}")),
                seats,
                "{shown}"
            );
            let shown = words(|ui| app.borrow_mut().exit_need(ui));
            assert_eq!(shown.contains(WIDTHS_LEAVE_SEATS_OUT), seats, "{shown}");
        }
    }
}
