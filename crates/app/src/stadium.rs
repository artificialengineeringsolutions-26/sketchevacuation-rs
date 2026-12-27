//! Stadium: the sketch tab (a field and stands drawn on a plan, built into rooms, doors, exits and seat rows) and
//! the generator window (a stadium from a capacity). The arithmetic is `es_core::stadium`, the same as the web
//! app's; the sketch is kept in the project under `sketch`, so it opens in either app.
use crate::app::{App, View};
use crate::plan::Cam;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke};
use es_core::stadium::{self as sd, Field, Sketch, SketchStand, Summary};
use es_core::Pt;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SkTool {
    Select,
    Field,
    Stand,
    Gate,
}
pub const TOOLS: [(SkTool, &str, &str, &str); 4] = [
    (SkTool::Select, "Select", "V", "Pick, move and stretch stands. Drag empty space to pan."),
    (SkTool::Field, "Field", "P", "Drag a rectangle for the field (pitch)."),
    (SkTool::Stand, "Stand", "T", "Click the start and the end of a stand along the field edge, or drag. Seats go on the side away from the field."),
    (SkTool::Gate, "Gate", "G", "Click the front or the back of an aisle to add or remove an exit there."),
];
#[derive(Clone, PartialEq, Debug)]
pub enum SkSel {
    Stand(String),
    Field,
}
#[derive(Clone, Debug)]
enum Drag {
    Pan,
    Field(Pt, Pt),
    /// stretching one end of a stand: its id, true for end b
    End(String, bool),
    Move(SkSel, Pt),
    NewStand,
}
pub struct StadiumUi {
    pub tool: SkTool,
    pub sel: Option<SkSel>,
    pub cam: Cam,
    /// the stand being drawn: start and current end
    pub pending: Option<(Pt, Pt)>,
    drag: Option<Drag>,
    /// the sketch changed since the model was last built from it
    pub dirty: bool,
    pub snap: bool,
    pub ortho: bool,
    pub show_gen: bool,
    pub gen: sd::Options,
    next_id: u32,
    /// an edit in the panel is under way (a number being dragged or typed): it is one Undo step
    held: bool,
    /// where the canvas was drawn last frame
    pub rect: Rect,
}
impl Default for StadiumUi {
    fn default() -> Self {
        StadiumUi {
            tool: SkTool::Stand,
            sel: None,
            cam: Cam {
                cx: 0.0,
                cy: 0.0,
                k: 6.0,
                fitted: false,
            },
            pending: None,
            drag: None,
            dirty: false,
            snap: true,
            ortho: true,
            show_gen: false,
            gen: sd::defaults("FIFA"),
            next_id: 1,
            held: false,
            rect: Rect::NOTHING,
        }
    }
}

const HUES: [Color32; 6] = [
    Color32::from_rgb(0x2f, 0x6f, 0xd0),
    Color32::from_rgb(0x7a, 0x4b, 0xc2),
    Color32::from_rgb(0x0f, 0x8a, 0x7d),
    Color32::from_rgb(0xc2, 0x6a, 0x00),
    Color32::from_rgb(0xb3, 0x36, 0x5b),
    Color32::from_rgb(0x4d, 0x7a, 0x1f),
];
const ACCENT: Color32 = Color32::from_rgb(0x1f, 0x6f, 0xeb);
const BAD: Color32 = Color32::from_rgb(200, 50, 40);
const INK: Color32 = Color32::from_rgb(30, 38, 50);

pub fn sketch(app: &App) -> Sketch {
    sd::sketch_of(&app.model).unwrap_or_default()
}
/// Write the sketch back into the project. `undo`: keep the model as it was for Undo first.
fn commit(app: &mut App, sk: &Sketch, undo: bool) {
    if undo {
        app.push_undo();
    }
    app.model
        .extra
        .insert("sketch".into(), sd::sketch_value(sk));
    app.stadium.dirty = true;
}
/// Ids for new rooms, doors, exits and seat rows: "u" and a number above every such id still in the project.
fn id_start(app: &App) -> u64 {
    let mut top = 0u64;
    let mut see = |v: &serde_json::Value| {
        if let Some(n) = v
            .get("id")
            .and_then(|i| i.as_str())
            .and_then(|s| s.strip_prefix('u'))
            .and_then(|s| s.parse::<u64>().ok())
        {
            top = top.max(n);
        }
    };
    for v in app.model.extra.values() {
        if let Some(a) = v.as_array() {
            a.iter().for_each(&mut see);
        }
    }
    top + 1
}
fn uid_from(start: u64) -> impl FnMut() -> String {
    let mut k = start;
    move || {
        k += 1;
        format!("u{}", k - 1)
    }
}

/// Build the model from the sketch (replaces rooms, doors, exits and seat rows; Undo brings the old model back).
pub fn build(app: &mut App, ctx: &egui::Context, and_run: bool) {
    let sk = sketch(app);
    if sk.stands.is_empty() {
        return;
    }
    app.push_undo();
    let mut uid = uid_from(id_start(app));
    let sm = sd::build_from_sketch(&mut app.model, &sk, &mut uid);
    app.stadium.dirty = false;
    after_build(app);
    let n = sm.stands.len();
    app.say(
        ctx,
        format!(
            "Built {} seats in {} stand{} from the sketch.{}",
            sd::thousands(sm.seats),
            n,
            if n > 1 { "s" } else { "" },
            if and_run {
                ""
            } else {
                " Press Run to evacuate it."
            }
        ),
    );
    if and_run {
        app.engine = 1;
        app.run(ctx);
    }
}
fn after_build(app: &mut App) {
    app.floor = 0;
    app.sel = None;
    app.draft.clear();
    app.cam.fitted = false;
    app.view = View::View3d;
    app.cam3.walls = 0.0;
}
/// Replace the model with a generated stadium (the generator window's button).
pub fn generate(app: &mut App, ctx: &egui::Context) {
    app.push_undo();
    let o = app.stadium.gen.clone();
    let mut uid = uid_from(id_start(app));
    let p = sd::build_generated(&mut app.model, &o, &mut uid);
    after_build(app);
    app.engine = if o.mode == "steering" { 2 } else { 1 };
    app.say(
        ctx,
        format!(
            "Generated {} seats in {} stand{}. This replaced the model on this file.",
            sd::thousands(p.seats),
            p.s,
            if p.s > 1 { "s" } else { "" }
        ),
    );
}
/// The web app's worked stadium: 10,000 seats in two facing stands, 20 wheelchair spaces and 20 companion seats.
pub fn load_generated_example(app: &mut App, ctx: &egui::Context) {
    app.stadium.gen = sd::Options {
        capacity: 10000.0,
        stands: 2.0,
        wc: 20.0,
        comp: 20.0,
        mode: "sfpe".into(),
        ..sd::defaults("FIFA")
    };
    generate(app, ctx);
    app.name = "Stadium example".into();
}
pub fn load_example(app: &mut App, ctx: &egui::Context) {
    let rule = sketch(app).rule;
    let sk = sd::example_sketch(&rule);
    commit(app, &sk, true);
    app.stadium.sel = None;
    app.stadium.cam.fitted = false;
    let sm = sd::sketch_summary(&sk, None);
    app.say(
        ctx,
        format!(
            "Sketch example: {} seats in 4 stands. Change any stand, then Build and run.",
            sd::thousands(sm.seats)
        ),
    );
}

/* ------------------------------------------------------------------ canvas -- */

fn fit(app: &mut App, r: Rect, sk: &Sketch, sm: &Summary) {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut g = |p: Pt| {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    };
    if let Some(f) = &sk.field {
        g([f.x0, f.y0]);
        g([f.x1, f.y1]);
    }
    for t in &sm.stands {
        t.poly.iter().for_each(|p| g(*p));
        g(sk.stands[t.ix].a);
        g(sk.stands[t.ix].b);
    }
    if !b[0].is_finite() {
        b = [-60.0, -45.0, 60.0, 45.0];
    }
    let m = 40.0;
    let k = ((r.width() - 2.0 * m) / (b[2] - b[0]).max(1.0) as f32)
        .min((r.height() - 2.0 * m) / (b[3] - b[1]).max(1.0) as f32);
    let c = &mut app.stadium.cam;
    c.k = k.clamp(0.2, 400.0);
    c.cx = ((b[0] + b[2]) / 2.0) as f32;
    c.cy = ((b[1] + b[3]) / 2.0) as f32;
    c.fitted = true;
}

/// Snap a screen point: to field corners and stand ends, else the 0.5 m grid and field edges; Ortho (or Shift)
/// keeps the line from `from` level or upright.
fn snap(
    app: &App,
    r: Rect,
    s: Pos2,
    sk: &Sketch,
    from: Option<Pt>,
    shift: bool,
    skip: Option<&str>,
) -> Pt {
    let cam = &app.stadium.cam;
    let tol = 10.0 / cam.k as f64;
    let mut p = cam.s2w(r, s);
    let mut corners: Vec<Pt> = vec![];
    if let Some(f) = &sk.field {
        corners.extend([[f.x0, f.y0], [f.x1, f.y0], [f.x1, f.y1], [f.x0, f.y1]]);
    }
    for t in sk.stands.iter().filter(|t| Some(t.id.as_str()) != skip) {
        corners.push(t.a);
        corners.push(t.b);
    }
    let best = corners
        .iter()
        .map(|q| ((q[0] - p[0]).hypot(q[1] - p[1]), *q))
        .filter(|(d, _)| *d < tol)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if let Some((_, q)) = best {
        return q;
    }
    if app.stadium.snap {
        p = [(p[0] / 0.5).round() * 0.5, (p[1] / 0.5).round() * 0.5];
    }
    if let Some(f) = &sk.field {
        if (p[0] - f.x0).abs() < tol {
            p[0] = f.x0;
        } else if (p[0] - f.x1).abs() < tol {
            p[0] = f.x1;
        }
        if (p[1] - f.y0).abs() < tol {
            p[1] = f.y0;
        } else if (p[1] - f.y1).abs() < tol {
            p[1] = f.y1;
        }
    }
    if let Some(a) = from {
        if app.stadium.ortho || shift {
            if (p[0] - a[0]).abs() > (p[1] - a[1]).abs() {
                p[1] = a[1];
            } else {
                p[0] = a[0];
            }
        }
    }
    p
}
fn in_poly(p: Pt, poly: &[Pt]) -> bool {
    let mut c = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            c = !c;
        }
        j = i;
    }
    c
}
fn hit(sk: &Sketch, sm: &Summary, p: Pt) -> Option<SkSel> {
    for t in sm.stands.iter().rev() {
        if in_poly(p, &t.poly) {
            return Some(SkSel::Stand(sk.stands[t.ix].id.clone()));
        }
    }
    let f = sk.field.as_ref()?;
    (p[0] >= f.x0 && p[0] <= f.x1 && p[1] >= f.y0 && p[1] <= f.y1).then_some(SkSel::Field)
}
/// The aisle end nearest the pointer: (stand index, aisle, back of the aisle?, where).
fn gate_at(cam: &Cam, r: Rect, sm: &Summary, s: Pos2) -> Option<(usize, usize, bool, Pt)> {
    let mut best: Option<(f32, (usize, usize, bool, Pt))> = None;
    for t in &sm.stands {
        let p = &t.p;
        for k in 0..=p.blocks {
            let um = k as f64 * (p.n as f64 * p.w + p.aisle) + p.aisle / 2.0;
            for (top, v) in [(false, -p.lateral), (true, p.dd)] {
                let w = t.f.at(um, v);
                let d = cam.w2s(r, w).distance(s);
                if d < 26.0 && best.as_ref().map_or(true, |b| d < b.0) {
                    best = Some((d, (t.ix, k, top, w)));
                }
            }
        }
    }
    best.map(|b| b.1)
}
fn finish_stand(app: &mut App, ctx: &egui::Context, sk: &mut Sketch) {
    let Some((a, b)) = app.stadium.pending.take() else {
        return;
    };
    if (b[0] - a[0]).hypot(b[1] - a[1]) < 3.0 {
        app.say(ctx, "A stand needs to be at least 3 m long.");
        return;
    }
    let name = sd::stand_name(sk, a, b);
    let mut id;
    loop {
        id = format!("s{}", app.stadium.next_id);
        app.stadium.next_id += 1;
        if !sk.stands.iter().any(|t| t.id == id) {
            break;
        }
    }
    let mut t = sd::new_sketch_stand(&sk.rule, a, b, &name, &id);
    if let Some(prev) = sk.stands.last() {
        // a new stand copies the settings of the one before
        t = SketchStand {
            id: t.id,
            name: t.name,
            a,
            b,
            flip: false,
            wc: 0,
            comp: 0,
            gates: Default::default(),
            ..prev.clone()
        };
    }
    sk.stands.push(t);
    commit(app, sk, true);
    app.stadium.sel = Some(SkSel::Stand(id.clone()));
    let sm = sd::sketch_summary(sk, None);
    if let Some(s) = sm.stands.last() {
        app.say(
            ctx,
            format!(
                "{name}: {} seats ({} block{} × {} rows × {}). Change rows and seats in its properties.",
                sd::thousands(s.p.seats),
                s.p.blocks,
                if s.p.blocks > 1 { "s" } else { "" },
                s.p.rows,
                s.p.n
            ),
        );
    }
}
fn remove_sel(app: &mut App, sk: &mut Sketch) {
    match app.stadium.sel.take() {
        Some(SkSel::Field) => sk.field = None,
        Some(SkSel::Stand(id)) => sk.stands.retain(|t| t.id != id),
        None => return,
    }
    commit(app, sk, true);
}

fn tag(painter: &egui::Painter, text: &str, at: Pos2, col: Color32, align: Align2, size: f32) {
    let g = painter.layout_no_wrap(text.into(), FontId::proportional(size), col);
    let r = align.anchor_size(at, g.size());
    painter.rect_filled(r.expand(2.0), 2.0, Color32::from_white_alpha(215));
    painter.galley(r.min, g, col);
}
fn draw_stand(
    painter: &egui::Painter,
    cam: &Cam,
    r: Rect,
    t: &sd::StandSummary,
    st: &SketchStand,
    col: Color32,
    sel: bool,
    bad: bool,
    labels: bool,
    fade: f32,
) {
    let (p, f, k) = (&t.p, &t.f, cam.k as f64);
    let quad = |u0: f64, v0: f64, u1: f64, v1: f64| -> Vec<Pos2> {
        f.rect(u0, v0, u1, v1)
            .iter()
            .map(|q| cam.w2s(r, *q))
            .collect()
    };
    let a = |c: Color32, m: f32| c.gamma_multiply(m * fade);
    painter.add(Shape::convex_polygon(
        quad(0.0, -p.lateral, p.l, 0.0),
        a(INK, 0.08),
        Stroke::new(1.0_f32, a(INK, 0.35)),
    ));
    let bay = p.n as f64 * p.w + p.aisle;
    for b in 0..=p.blocks {
        let u0 = b as f64 * bay;
        painter.add(Shape::convex_polygon(
            quad(u0, 0.0, u0 + p.aisle, p.dd),
            a(Color32::WHITE, 0.9),
            Stroke::new(1.0_f32, a(INK, 0.3)),
        ));
        if b == p.blocks {
            break;
        }
        let (b0, b1) = (u0 + p.aisle, u0 + p.aisle + p.n as f64 * p.w);
        painter.add(Shape::convex_polygon(
            quad(b0, 0.0, b1, p.dd),
            a(col, 0.22),
            Stroke::new(1.0_f32, a(col, 0.8)),
        ));
        if p.d * k > 3.5 {
            let w = ((p.d - p.clear) * k * 0.6).clamp(1.0, 3.0) as f32;
            for row in 0..p.rows {
                let v = row as f64 * p.d + p.clear + (p.d - p.clear) / 2.0;
                painter.line_segment(
                    [cam.w2s(r, f.at(b0 + 0.1, v)), cam.w2s(r, f.at(b1 - 0.1, v))],
                    Stroke::new(w, a(col, 0.75)),
                );
            }
        }
    }
    let outline: Vec<Pos2> = t.poly.iter().map(|q| cam.w2s(r, *q)).collect();
    let oc = if bad {
        BAD
    } else if sel {
        ACCENT
    } else {
        a(INK, 0.6)
    };
    painter.add(Shape::closed_line(
        outline,
        Stroke::new(if sel || bad { 2.2_f32 } else { 1.2_f32 }, oc),
    ));
    // exits
    let ew = (0.5 * k).clamp(3.0, 7.0) as f32;
    let exit = a(crate::plan::EXIT, 1.0);
    for (list, v) in [(&t.voms, -p.lateral), (&t.tops, p.dd)] {
        for q in list.iter() {
            let u0 = *q as f64 * bay;
            painter.line_segment(
                [
                    cam.w2s(r, f.at(u0 + 0.05, v)),
                    cam.w2s(r, f.at(u0 + p.aisle - 0.05, v)),
                ],
                Stroke::new(ew, exit),
            );
        }
    }
    if st.ends {
        for u in [0.0, p.l] {
            painter.line_segment(
                [
                    cam.w2s(r, f.at(u, -p.lateral + 0.05)),
                    cam.w2s(r, f.at(u, -0.05)),
                ],
                Stroke::new(ew, exit),
            );
        }
    }
    if sel {
        painter.extend(Shape::dashed_line(
            &[cam.w2s(r, st.a), cam.w2s(r, st.b)],
            Stroke::new(1.5_f32, ACCENT),
            5.0,
            4.0,
        ));
        for e in [st.a, st.b] {
            painter.circle(
                cam.w2s(r, e),
                6.0,
                Color32::WHITE,
                Stroke::new(2.0_f32, ACCENT),
            );
        }
    }
    if labels && p.l * k > 60.0 {
        let m = cam.w2s(r, f.at(p.l / 2.0, p.dd / 2.0));
        tag(
            painter,
            &st.name,
            m + egui::vec2(0.0, -9.0),
            INK,
            Align2::CENTER_CENTER,
            13.0,
        );
        let mut line = format!(
            "{} seats · {} × {} × {}",
            sd::thousands(p.seats),
            p.blocks,
            p.rows,
            p.n
        );
        if st.wc > 0 {
            line += &format!(" · {} wheelchair", st.wc);
        }
        tag(
            painter,
            &line,
            m + egui::vec2(0.0, 9.0),
            Color32::from_gray(90),
            Align2::CENTER_CENTER,
            11.0,
        );
    }
}

/// The sketch canvas (the middle of the window on the Stadium sketch view).
pub fn canvas(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let r = resp.rect;
    app.stadium.rect = r;
    let mut sk = sketch(app);
    let mut sm = sd::sketch_summary(&sk, None);
    if !app.stadium.cam.fitted {
        fit(app, r, &sk, &sm);
    }
    let shift = ui.input(|i| i.modifiers.shift);
    let hover = resp.hover_pos();
    // keys
    if !ctx.wants_keyboard_input() {
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k) && !i.modifiers.command);
        for (key, t) in [
            (egui::Key::V, SkTool::Select),
            (egui::Key::P, SkTool::Field),
            (egui::Key::T, SkTool::Stand),
            (egui::Key::G, SkTool::Gate),
        ] {
            if pressed(key) {
                app.stadium.tool = t;
                app.stadium.pending = None;
            }
        }
        if pressed(egui::Key::Escape) {
            app.stadium.pending = None;
            app.stadium.drag = None;
            app.stadium.sel = None;
        }
        if (pressed(egui::Key::Delete) || pressed(egui::Key::Backspace))
            && app.stadium.sel.is_some()
        {
            remove_sel(app, &mut sk);
            sm = sd::sketch_summary(&sk, None);
        }
        if pressed(egui::Key::F) {
            app.stadium.cam.fitted = false;
        }
        if pressed(egui::Key::F8) {
            app.stadium.ortho = !app.stadium.ortho;
        }
        if pressed(egui::Key::F9) {
            app.stadium.snap = !app.stadium.snap;
        }
    }
    // zoom about the pointer
    if let Some(h) = hover {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 {
            let before = app.stadium.cam.s2w(r, h);
            let c = &mut app.stadium.cam;
            c.k = (c.k * (1.0 + s * 0.0015)).clamp(0.2, 400.0);
            let after = c.s2w(r, h);
            c.cx += (before[0] - after[0]) as f32;
            c.cy += (before[1] - after[1]) as f32;
        }
        app.cursor = app.stadium.cam.s2w(r, h);
    }
    let tool = app.stadium.tool;
    let primary = egui::PointerButton::Primary;
    // press and drag
    if resp.drag_started() {
        let s0 = ui
            .input(|i| i.pointer.press_origin())
            .or(hover)
            .unwrap_or(r.center());
        let w0 = app.stadium.cam.s2w(r, s0);
        app.stadium.drag = Some(if !resp.dragged_by(primary) {
            Drag::Pan
        } else {
            match tool {
                SkTool::Stand => {
                    if app.stadium.pending.is_none() {
                        let a = snap(app, r, s0, &sk, None, shift, None);
                        app.stadium.pending = Some((a, a));
                    }
                    Drag::NewStand
                }
                SkTool::Field => {
                    let a = snap(app, r, s0, &sk, None, false, None);
                    Drag::Field(a, a)
                }
                SkTool::Gate => Drag::Pan,
                SkTool::Select => {
                    let handle = match &app.stadium.sel {
                        Some(SkSel::Stand(id)) => {
                            sk.stands.iter().find(|t| &t.id == id).and_then(|t| {
                                [(t.a, false), (t.b, true)]
                                    .into_iter()
                                    .find(|(q, _)| app.stadium.cam.w2s(r, *q).distance(s0) < 10.0)
                                    .map(|(_, e)| (t.id.clone(), e))
                            })
                        }
                        _ => None,
                    };
                    if let Some((id, end)) = handle {
                        app.push_undo();
                        Drag::End(id, end)
                    } else if let Some(h) = hit(&sk, &sm, w0) {
                        app.stadium.sel = Some(h.clone());
                        app.push_undo();
                        Drag::Move(h, w0)
                    } else {
                        Drag::Pan
                    }
                }
            }
        });
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        let cur = hover.or(resp.interact_pointer_pos()).unwrap_or(r.center());
        match app.stadium.drag.clone() {
            Some(Drag::Pan) => {
                let c = &mut app.stadium.cam;
                c.cx -= d.x / c.k;
                c.cy -= d.y / c.k;
            }
            Some(Drag::Field(a, _)) => {
                let b = snap(app, r, cur, &sk, None, false, None);
                app.stadium.drag = Some(Drag::Field(a, b));
            }
            Some(Drag::NewStand) => {
                if let Some((a, _)) = app.stadium.pending {
                    let b = snap(app, r, cur, &sk, Some(a), shift, None);
                    app.stadium.pending = Some((a, b));
                }
            }
            Some(Drag::End(id, end)) => {
                if let Some(i) = sk.stands.iter().position(|t| t.id == id) {
                    let other = if end { sk.stands[i].a } else { sk.stands[i].b };
                    let q = snap(app, r, cur, &sk, Some(other), shift, Some(&id));
                    if end {
                        sk.stands[i].b = q;
                    } else {
                        sk.stands[i].a = q;
                    }
                    commit(app, &sk, false);
                }
            }
            Some(Drag::Move(what, start)) => {
                let w = app.stadium.cam.s2w(r, cur);
                let (mut dx, mut dy) = (w[0] - start[0], w[1] - start[1]);
                if app.stadium.snap {
                    dx = (dx / 0.5).round() * 0.5;
                    dy = (dy / 0.5).round() * 0.5;
                }
                if dx != 0.0 || dy != 0.0 {
                    match &what {
                        SkSel::Stand(id) => {
                            if let Some(t) = sk.stands.iter_mut().find(|t| &t.id == id) {
                                t.a = [t.a[0] + dx, t.a[1] + dy];
                                t.b = [t.b[0] + dx, t.b[1] + dy];
                            }
                        }
                        SkSel::Field => {
                            if let Some(f) = &mut sk.field {
                                *f = Field {
                                    x0: f.x0 + dx,
                                    y0: f.y0 + dy,
                                    x1: f.x1 + dx,
                                    y1: f.y1 + dy,
                                };
                            }
                        }
                    }
                    app.stadium.drag = Some(Drag::Move(what, [start[0] + dx, start[1] + dy]));
                    commit(app, &sk, false);
                }
            }
            None => {}
        }
    }
    if resp.drag_stopped() {
        match app.stadium.drag.take() {
            Some(Drag::Field(a, b)) => {
                let f = Field {
                    x0: a[0].min(b[0]),
                    y0: a[1].min(b[1]),
                    x1: a[0].max(b[0]),
                    y1: a[1].max(b[1]),
                };
                if f.x1 - f.x0 >= 2.0 && f.y1 - f.y0 >= 2.0 {
                    sk.field = Some(f);
                    commit(app, &sk, true);
                    app.stadium.sel = Some(SkSel::Field);
                }
            }
            Some(Drag::NewStand) => finish_stand(app, &ctx, &mut sk),
            _ => {}
        }
    }
    if resp.clicked() {
        if let Some(s) = resp.interact_pointer_pos() {
            match tool {
                SkTool::Stand => match app.stadium.pending {
                    None => {
                        let a = snap(app, r, s, &sk, None, shift, None);
                        app.stadium.pending = Some((a, a));
                    }
                    Some((a, _)) => {
                        let b = snap(app, r, s, &sk, Some(a), shift, None);
                        app.stadium.pending = Some((a, b));
                        finish_stand(app, &ctx, &mut sk);
                    }
                },
                SkTool::Gate => {
                    if let Some((ix, k, top, _)) = gate_at(&app.stadium.cam, r, &sm, s) {
                        let blocks = sm
                            .stands
                            .iter()
                            .find(|t| t.ix == ix)
                            .map(|t| t.p.blocks)
                            .unwrap_or(0);
                        let cur = sd::gate_on(&sk.stands[ix], top, k, blocks);
                        let st = &mut sk.stands[ix];
                        if top {
                            &mut st.gates.top
                        } else {
                            &mut st.gates.vom
                        }
                        .insert(k as u32, !cur);
                        let msg = format!(
                            "{} the {} of {} aisle {}.",
                            if cur {
                                "Removed the exit at"
                            } else {
                                "Added an exit at"
                            },
                            if top { "back" } else { "front" },
                            st.name,
                            k + 1
                        );
                        commit(app, &sk, true);
                        app.say(&ctx, msg);
                    }
                }
                SkTool::Select => app.stadium.sel = hit(&sk, &sm, app.stadium.cam.s2w(r, s)),
                SkTool::Field => {}
            }
        }
    }
    // a stand being drawn by two clicks follows the pointer
    if let (Some((a, _)), Some(h), false) = (app.stadium.pending, hover, resp.dragged()) {
        let b = snap(app, r, h, &sk, Some(a), shift, None);
        app.stadium.pending = Some((a, b));
    }
    let sm = sd::sketch_summary(&sk, None);
    let cam = app.stadium.cam;

    /* ---- drawing ---- */
    painter.rect_filled(r, 0.0, Color32::from_rgb(246, 247, 249));
    let k = cam.k;
    let step = if k > 25.0 {
        1.0
    } else if k > 5.0 {
        5.0
    } else if k > 1.2 {
        10.0
    } else {
        50.0
    };
    let (tl, br) = (cam.s2w(r, r.min), cam.s2w(r, r.max));
    let line = |strong: bool| {
        Stroke::new(
            1.0_f32,
            Color32::from_black_alpha(if strong { 23 } else { 11 }),
        )
    };
    let mut x = (tl[0] / step).floor() * step;
    while x <= br[0] {
        let s = cam.w2s(r, [x, 0.0]).x;
        painter.line_segment(
            [Pos2::new(s, r.top()), Pos2::new(s, r.bottom())],
            line((x / (step * 5.0)).fract() == 0.0),
        );
        x += step;
    }
    let mut y = (tl[1] / step).floor() * step;
    while y <= br[1] {
        let s = cam.w2s(r, [0.0, y]).y;
        painter.line_segment(
            [Pos2::new(r.left(), s), Pos2::new(r.right(), s)],
            line((y / (step * 5.0)).fract() == 0.0),
        );
        y += step;
    }
    let live = match &app.stadium.drag {
        Some(Drag::Field(a, b)) => Some(Field {
            x0: a[0].min(b[0]),
            y0: a[1].min(b[1]),
            x1: a[0].max(b[0]),
            y1: a[1].max(b[1]),
        }),
        _ => None,
    };
    if let Some(f) = live.or(sk.field) {
        let fr = Rect::from_two_pos(cam.w2s(r, [f.x0, f.y0]), cam.w2s(r, [f.x1, f.y1]));
        painter.rect_filled(fr, 0.0, Color32::from_rgba_unmultiplied(52, 140, 74, 72));
        let white = Stroke::new(1.5_f32, Color32::from_white_alpha(230));
        painter.rect_stroke(fr, 0.0, white);
        if f.x1 - f.x0 >= f.y1 - f.y0 {
            painter.line_segment(
                [
                    Pos2::new(fr.center().x, fr.top()),
                    Pos2::new(fr.center().x, fr.bottom()),
                ],
                white,
            );
        } else {
            painter.line_segment(
                [
                    Pos2::new(fr.left(), fr.center().y),
                    Pos2::new(fr.right(), fr.center().y),
                ],
                white,
            );
        }
        painter.circle_stroke(fr.center(), fr.width().min(fr.height()) * 0.12, white);
        if app.stadium.sel == Some(SkSel::Field) {
            painter.rect_stroke(fr.expand(3.0), 0.0, Stroke::new(2.0_f32, ACCENT));
        }
        tag(
            &painter,
            &format!("Field {:.1} × {:.1} m", f.x1 - f.x0, f.y1 - f.y0),
            fr.left_top() + egui::vec2(6.0, 6.0),
            if live.is_some() {
                ACCENT
            } else {
                Color32::from_rgb(0x2c, 0x6b, 0x3c)
            },
            Align2::LEFT_TOP,
            12.0,
        );
    }
    for (i, t) in sm.stands.iter().enumerate() {
        let st = &sk.stands[t.ix];
        let bad = sm.warn.iter().any(|w| w.starts_with(&st.name));
        let sel = app.stadium.sel == Some(SkSel::Stand(st.id.clone()));
        draw_stand(
            &painter,
            &cam,
            r,
            t,
            st,
            HUES[i % HUES.len()],
            sel,
            bad,
            app.labels,
            1.0,
        );
    }
    if let Some((a, b)) = app.stadium.pending {
        if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.5 {
            let mut tmp = sd::new_sketch_stand(&sk.rule, a, b, "New stand", "new");
            if let Some(prev) = sk.stands.last() {
                tmp = SketchStand {
                    id: tmp.id,
                    name: tmp.name,
                    a,
                    b,
                    flip: false,
                    wc: 0,
                    comp: 0,
                    gates: Default::default(),
                    ..prev.clone()
                };
            }
            let p = sd::sketch_plan(&tmp, &sk.rule, None);
            let f = sd::sketch_frame(&tmp, &p, sk.field.as_ref());
            let voms = (0..=p.blocks)
                .filter(|q| sd::gate_on(&tmp, false, *q, p.blocks))
                .collect();
            let tops = (0..=p.blocks)
                .filter(|q| sd::gate_on(&tmp, true, *q, p.blocks))
                .collect();
            let poly = f.rect(0.0, -p.lateral, p.l, p.dd);
            let label = format!(
                "{:.1} m  ·  {} seats",
                p.lf.unwrap_or(0.0),
                sd::thousands(p.seats)
            );
            let t = sd::StandSummary {
                ix: 0,
                p,
                f,
                voms,
                tops,
                exits: 0,
                poly,
            };
            draw_stand(
                &painter, &cam, r, &t, &tmp, ACCENT, false, false, false, 0.55,
            );
            painter.extend(Shape::dashed_line(
                &[cam.w2s(r, a), cam.w2s(r, b)],
                Stroke::new(2.0_f32, ACCENT),
                6.0,
                4.0,
            ));
            let m = cam.w2s(r, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
            tag(
                &painter,
                &label,
                m + egui::vec2(0.0, -14.0),
                ACCENT,
                Align2::CENTER_CENTER,
                12.0,
            );
        }
        painter.circle_filled(cam.w2s(r, a), 4.0, ACCENT);
    } else if let (Some(h), true) = (hover, matches!(tool, SkTool::Stand | SkTool::Field)) {
        painter.circle_filled(
            cam.w2s(r, snap(app, r, h, &sk, None, false, None)),
            3.0,
            ACCENT,
        );
    }
    if let (SkTool::Gate, Some(h)) = (tool, hover) {
        if let Some((ix, kk, top, w)) = gate_at(&cam, r, &sm, h) {
            let blocks = sm
                .stands
                .iter()
                .find(|t| t.ix == ix)
                .map(|t| t.p.blocks)
                .unwrap_or(0);
            let on = sd::gate_on(&sk.stands[ix], top, kk, blocks);
            let col = if on { BAD } else { crate::plan::EXIT };
            let q = cam.w2s(r, w);
            painter.circle_stroke(q, 12.0, Stroke::new(2.0_f32, col));
            tag(
                &painter,
                &format!(
                    "{} {} of aisle {}",
                    if on { "Remove exit:" } else { "Add exit:" },
                    if top { "back" } else { "front" },
                    kk + 1
                ),
                q + egui::vec2(16.0, -14.0),
                col,
                Align2::LEFT_CENTER,
                12.0,
            );
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    if sk.stands.is_empty() && sk.field.is_none() && live.is_none() {
        painter.text(r.center() + egui::vec2(0.0, -10.0), Align2::CENTER_CENTER, "Draw the field with the Field tool, then draw each stand along its edge with the Stand tool.", FontId::proportional(14.0), Color32::from_gray(110));
        painter.text(
            r.center() + egui::vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            "Or load the worked example from the panel on the right.",
            FontId::proportional(14.0),
            Color32::from_gray(110),
        );
    }
    if let Some((a, b)) = app.stadium.pending {
        painter.text(
            r.left_bottom() + egui::vec2(10.0, -10.0),
            Align2::LEFT_BOTTOM,
            format!("stand length {:.2} m", (b[0] - a[0]).hypot(b[1] - a[1])),
            FontId::monospace(12.0),
            Color32::from_gray(70),
        );
    }
}

/* ------------------------------------------------------------------- panel -- */

fn kv(ui: &mut egui::Ui, items: &[(&str, String)]) {
    ui.horizontal_wrapped(|ui| {
        for (a, b) in items {
            ui.label(RichText::new(*a).weak());
            ui.label(RichText::new(b).strong());
            ui.add_space(8.0);
        }
    });
}
fn warn(ui: &mut egui::Ui, t: &str) {
    ui.colored_label(Color32::from_rgb(180, 60, 30), t);
}
fn note(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).weak());
}

/// The right-hand panel of the Stadium sketch view.
pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut sk = sketch(app);
    let before = sk.clone();
    let sm = sd::sketch_summary(&sk, None);
    let mut act: Option<&str> = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Stadium sketch");
        note(ui, "Draw the field, then each stand along the field edge (Stand tool: click the start and the end). Blocks fill the drawn length; aisles, seat rows and exits follow the design rule and each stand's settings. Gate tool: click the front or back of an aisle to add or remove an exit. Build the model when the sketch is ready.");
        let sel = app.stadium.sel.clone();
        if let Some(SkSel::Stand(id)) = &sel {
            if let Some(i) = sk.stands.iter().position(|t| &t.id == id) {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("Selected stand");
                    if ui.small_button("Done").clicked() {
                        app.stadium.sel = None;
                    }
                });
                let t = &mut sk.stands[i];
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let mut name = t.name.clone();
                    if ui.add(egui::TextEdit::singleline(&mut name).char_limit(30)).changed() {
                        t.name = if name.is_empty() { "Stand".into() } else { name };
                    }
                });
                egui::Grid::new("sk_stand").num_columns(2).show(ui, |ui| {
                    let f = |ui: &mut egui::Ui, label: &str, v: &mut f64, lo: f64, hi: f64, speed: f64| {
                        ui.label(label);
                        ui.add(egui::DragValue::new(v).range(lo..=hi).speed(speed).max_decimals(2));
                        ui.end_row();
                    };
                    let n = |ui: &mut egui::Ui, label: &str, v: &mut u32, lo: u32, hi: u32| {
                        ui.label(label);
                        ui.add(egui::DragValue::new(v).range(lo..=hi));
                        ui.end_row();
                    };
                    n(ui, "Rows", &mut t.rows, 1, 300);
                    n(ui, "Seats between aisles", &mut t.n, 1, 200);
                    f(ui, "Seat width, m", &mut t.w, 0.3, 2.0, 0.01);
                    f(ui, "Row depth, m", &mut t.d, 0.4, 3.0, 0.01);
                    f(ui, "Clearway between rows, m", &mut t.clear, 0.2, 2.9, 0.01);
                    f(ui, "Rise per row, m", &mut t.riser, 0.0, 1.5, 0.01);
                    f(ui, "Aisle width, m", &mut t.aisle, 0.3, 10.0, 0.05);
                    f(ui, "Front gangway width, m", &mut t.lateral, 0.3, 20.0, 0.05);
                    n(ui, "Wheelchair spaces", &mut t.wc, 0, 5000);
                    n(ui, "Companion seats", &mut t.comp, 0, 5000);
                });
                t.clear = t.clear.min(t.d - 0.1).max(0.2);
                let was = t.vom;
                egui::ComboBox::from_label("Exits at the front of the aisles")
                    .selected_text(match t.vom { 0 => "None".into(), 1 => "At every aisle".into(), 2 => "Every 2nd aisle".into(), 3 => "Every 3rd aisle".into(), k => format!("Every {k}th aisle") })
                    .show_ui(ui, |ui| {
                        for (v, name) in [(0, "None"), (1, "At every aisle"), (2, "Every 2nd aisle"), (3, "Every 3rd aisle")] {
                            ui.selectable_value(&mut t.vom, v, name);
                        }
                    });
                if t.vom != was {
                    t.gates.vom.clear();
                }
                if ui.checkbox(&mut t.top, "Exits at the back of every aisle").changed() {
                    t.gates.top.clear();
                }
                ui.checkbox(&mut t.ends, "Exits at both ends of the front gangway");
                if let Some(s) = sm.stands.iter().find(|s| s.ix == i) {
                    let p = &s.p;
                    kv(ui, &[("Seats", sd::thousands(p.seats)), ("Blocks × rows × seats", format!("{} × {} × {}", p.blocks, p.rows, p.n)), ("Exits", s.exits.to_string())]);
                    kv(ui, &[("Drawn / used length", format!("{:.1} / {:.1} m", p.lf.unwrap_or(0.0), p.l)), ("Depth / height", format!("{:.1} / {:.1} m", p.dd, p.height)), ("Rake", format!("{:.1}°", p.slope))]);
                    kv(ui, &[("Aisle width", format!("{:.2} m", p.aisle)), ("Aisle serves", format!("{} people", p.served)), (&format!("Clears in {} min", sd::FLOW_MINUTES), format!("{} people", p.aisle_cap))]);
                    for w in &p.warn {
                        warn(ui, w);
                    }
                }
                note(ui, "Rise per row: set it from the sightline design. 0.35 m is a starting value only.");
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Seats on the other side").clicked() {
                        t.flip = !t.flip;
                    }
                    if ui.small_button("Reverse direction").clicked() {
                        std::mem::swap(&mut t.a, &mut t.b);
                        t.flip = !t.flip;
                    }
                    if ui.small_button("Reset gates").clicked() {
                        t.gates = Default::default();
                    }
                    if ui.small_button("Delete stand").clicked() {
                        act = Some("delete");
                    }
                });
            }
        } else if let (Some(SkSel::Field), Some(f)) = (&sel, sk.field.as_mut()) {
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("Field");
                if ui.small_button("Done").clicked() {
                    app.stadium.sel = None;
                }
            });
            let (mut l, mut w) = (f.x1 - f.x0, f.y1 - f.y0);
            let (cx, cy) = ((f.x0 + f.x1) / 2.0, (f.y0 + f.y1) / 2.0);
            ui.horizontal(|ui| {
                ui.label("Length (across), m");
                ui.add(egui::DragValue::new(&mut l).range(2.0..=1000.0).speed(0.5).max_decimals(2));
                ui.label("Width (up), m");
                ui.add(egui::DragValue::new(&mut w).range(2.0..=1000.0).speed(0.5).max_decimals(2));
            });
            *f = Field { x0: cx - l / 2.0, y0: cy - w / 2.0, x1: cx + l / 2.0, y1: cy + w / 2.0 };
            note(ui, "The field is only a guide for drawing: it is not walkable in the model and nobody evacuates onto it.");
            if ui.small_button("Delete field").clicked() {
                act = Some("delete");
            }
        }
        ui.separator();
        ui.strong("Sketch");
        egui::ComboBox::from_label("Design rule").selected_text(sd::rule(&sk.rule).map(|r| r.name).unwrap_or("")).width(250.0).show_ui(ui, |ui| {
            for r in &sd::RULES {
                ui.selectable_value(&mut sk.rule, r.key.to_string(), r.name);
            }
        });
        kv(ui, &[("Seats", sd::thousands(sm.seats)), ("Wheelchair + companion", format!("{} + {}", sm.wc, sm.comp)), ("Stands", sm.stands.len().to_string()), ("Exits", sm.exits.to_string())]);
        if sm.stands.is_empty() {
            note(ui, "No stands yet.");
        } else {
            egui::Grid::new("sk_table").striped(true).num_columns(4).show(ui, |ui| {
                for h in ["Stand", "Seats", "Length", "Exits"] {
                    ui.label(RichText::new(h).weak());
                }
                ui.end_row();
                for s in &sm.stands {
                    let st = &sk.stands[s.ix];
                    if ui.link(&st.name).clicked() {
                        app.stadium.sel = Some(SkSel::Stand(st.id.clone()));
                        app.stadium.tool = SkTool::Select;
                    }
                    ui.label(sd::thousands(s.p.seats));
                    ui.label(format!("{:.1} m", s.p.l));
                    ui.label(s.exits.to_string());
                    ui.end_row();
                }
            });
        }
        for w in &sm.warn {
            warn(ui, w);
        }
        let can = !sm.stands.is_empty();
        ui.horizontal(|ui| {
            if ui.add_enabled(can, egui::Button::new(RichText::new("Build and run").strong().color(Color32::WHITE)).fill(Color32::from_rgb(20, 130, 70))).clicked() {
                act = Some("run");
            }
            if ui.add_enabled(can, egui::Button::new("Build the model")).clicked() {
                act = Some("build");
            }
        });
        if app.stadium.dirty && !app.model.rooms.is_empty() {
            note(ui, "The sketch has changed since the model was built: build it again before a run.");
        }
        note(ui, "Building replaces the rooms, doors, exits and seat rows of the model with the sketch (Undo brings the old model back). Each person starts at a seat; wheelchair users and companions start on the front gangway. Stands are flat in the plan and raked in 3D; aisles are slowed by the SFPE stair factor for their steps.");
        ui.horizontal(|ui| {
            if ui.small_button("Load the sketch example").clicked() {
                act = Some("example");
            }
            if ui.add_enabled(!sk.stands.is_empty() || sk.field.is_some(), egui::Button::new("Clear the sketch").small()).clicked() {
                act = Some("clear");
            }
            if ui.small_button("Stadium setup…").clicked() {
                app.stadium.show_gen = true;
            }
        });
        if let Some(r) = sd::rule(&sk.rule) {
            ui.label(RichText::new(format!("{}.", r.name)).strong());
            note(ui, &r.note());
        }
        note(ui, "Not modelled: concourses, stairs and routes beyond each exit, and the space between stands. Rise per row 0.35 m is a placeholder: set it from the sightline design.");
        note(ui, "Screening tool: not reviewed by a registered fire engineer.");
    });
    if sk != before {
        // one Undo step per edit, not per frame of a drag on a number
        let undo = !app.stadium.held;
        commit(app, &sk, undo);
        app.stadium.held = true;
    }
    if !ctx.input(|i| i.pointer.any_down()) && ctx.memory(|m| m.focused().is_none()) {
        app.stadium.held = false;
    }
    match act {
        Some("delete") => remove_sel(app, &mut sk),
        Some("clear") => {
            sk.stands.clear();
            sk.field = None;
            app.stadium.sel = None;
            commit(app, &sk, true);
        }
        Some("example") => load_example(app, &ctx),
        Some("build") => build(app, &ctx, false),
        Some("run") => build(app, &ctx, true),
        _ => {}
    }
}

/// Model > Stadium setup: the seating schedule and the generator (a stadium from a capacity).
pub fn gen_window(app: &mut App, ctx: &egui::Context) {
    let mut open = app.stadium.show_gen;
    let mut go: Option<&str> = None;
    egui::Window::new("Stadium setup").open(&mut open).default_width(470.0).vscroll(true).show(ctx, |ui| {
        // seating schedule
        let rows: Vec<(String, u32)> = app.model.rooms.iter().filter(|r| r.seating.is_some()).map(|r| (r.name.clone(), es_core::loads::room_load(r))).collect();
        ui.strong("Seating schedule");
        if rows.is_empty() {
            note(ui, "No seating areas yet. Generate a stadium below, or draw one on the Stadium sketch view.");
        } else {
            let total: u32 = rows.iter().map(|r| r.1).sum();
            let all: u32 = app.model.rooms.iter().map(es_core::loads::room_load).sum();
            egui::CollapsingHeader::new(format!("{} seating areas, {} people present ({} in the model)", rows.len(), sd::thousands(total as u64), sd::thousands(all as u64))).show(ui, |ui| {
                egui::Grid::new("seat_sched").striped(true).show(ui, |ui| {
                    for (n, l) in &rows {
                        ui.label(n);
                        ui.label(l.to_string());
                        ui.end_row();
                    }
                });
            });
        }
        ui.separator();
        ui.strong("Generate a stadium");
        let o = &mut app.stadium.gen;
        let was = o.rule.clone();
        egui::ComboBox::from_label("Design rule").selected_text(sd::rule(&o.rule).map(|r| r.name).unwrap_or("")).width(270.0).show_ui(ui, |ui| {
            for r in &sd::RULES {
                ui.selectable_value(&mut o.rule, r.key.to_string(), r.name);
            }
        });
        if o.rule != was {
            if let Some(r) = sd::rule(&o.rule) {
                o.seat_w = r.seat_w;
                o.row_d = r.row_d;
                o.aisle = r.aisle;
                o.lateral = r.lateral;
                if let Some(p2) = r.per_two {
                    o.per_aisle = p2 as f64;
                }
            }
        }
        egui::Grid::new("gen").num_columns(4).show(ui, |ui| {
            let f = |ui: &mut egui::Ui, label: &str, v: &mut f64, lo: f64, hi: f64, speed: f64| {
                ui.label(label);
                ui.add(egui::DragValue::new(v).range(lo..=hi).speed(speed).max_decimals(2));
            };
            f(ui, "Seating capacity", &mut o.capacity, 1.0, 200000.0, 100.0);
            ui.label("Number of stands");
            egui::ComboBox::from_id_salt("gen_s").selected_text(match o.stands as u32 { 1 => "1", 2 => "2 (facing)", 3 => "3", _ => "4 (bowl)" }).show_ui(ui, |ui| {
                for (v, n) in [(1.0, "1"), (2.0, "2 (facing)"), (3.0, "3"), (4.0, "4 (bowl)")] {
                    ui.selectable_value(&mut o.stands, v, n);
                }
            });
            ui.end_row();
            f(ui, "Seats between aisles", &mut o.per_aisle, 1.0, 200.0, 1.0);
            ui.label("Rows per stand (0 = auto)");
            let mut rows = o.rows.unwrap_or(0.0);
            ui.add(egui::DragValue::new(&mut rows).range(0.0..=300.0).speed(1.0).max_decimals(0));
            o.rows = (rows > 0.0).then_some(rows);
            ui.end_row();
            f(ui, "Seat width, m", &mut o.seat_w, 0.3, 2.0, 0.01);
            f(ui, "Row depth, m", &mut o.row_d, 0.4, 3.0, 0.01);
            ui.end_row();
            f(ui, "Clearway between rows, m", &mut o.clear, 0.2, 2.0, 0.01);
            f(ui, "Rise per row, m", &mut o.riser, 0.0, 1.5, 0.01);
            ui.end_row();
            f(ui, "Aisle width, m (least)", &mut o.aisle, 0.3, 10.0, 0.05);
            ui.label("Size the aisles");
            egui::ComboBox::from_id_salt("gen_a").selected_text(if o.size_aisles == "flow" { "For the flow in the time below" } else { "Rule minimum" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut o.size_aisles, "min".to_string(), "Rule minimum");
                ui.selectable_value(&mut o.size_aisles, "flow".to_string(), "For the flow in the time below");
            });
            ui.end_row();
            f(ui, "Front gangway width, m", &mut o.lateral, 0.3, 10.0, 0.05);
            ui.label("Time to clear the stand");
            egui::ComboBox::from_id_salt("gen_t").selected_text(format!("{} min", o.flow_min)).show_ui(ui, |ui| {
                for (v, n) in [(8.0, "8 min (low fire risk)"), (6.0, "6 min (medium fire risk)"), (2.5, "2.5 min (high fire risk)")] {
                    ui.selectable_value(&mut o.flow_min, v, n);
                }
            });
            ui.end_row();
            ui.label("Vomitories");
            egui::ComboBox::from_id_salt("gen_v").selected_text(match o.vom_every as u32 { 1 => "At every aisle", 2 => "Every 2nd aisle", _ => "Every 3rd aisle" }).show_ui(ui, |ui| {
                for (v, n) in [(1.0, "At every aisle"), (2.0, "Every 2nd aisle"), (3.0, "Every 3rd aisle")] {
                    ui.selectable_value(&mut o.vom_every, v, n);
                }
            });
            f(ui, "Field length, m", &mut o.field_l, 1.0, 1000.0, 1.0);
            ui.end_row();
            f(ui, "Field width, m", &mut o.field_w, 1.0, 1000.0, 1.0);
            f(ui, "Wheelchair spaces (total)", &mut o.wc, 0.0, 5000.0, 1.0);
            ui.end_row();
            f(ui, "Companion seats (total)", &mut o.comp, 0.0, 5000.0, 1.0);
            ui.label("Movement");
            egui::ComboBox::from_id_salt("gen_m").selected_text(if o.mode == "steering" { "Steering (slow above ~2,000)" } else { "SFPE (fast, any size)" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut o.mode, "sfpe".to_string(), "SFPE (fast, any size)");
                ui.selectable_value(&mut o.mode, "steering".to_string(), "Steering (slow above ~2,000)");
            });
            ui.end_row();
        });
        let p = sd::plan(o);
        kv(ui, &[("Seats", sd::thousands(p.seats)), ("Per stand", sd::thousands(p.seats_stand)), ("Rows × blocks", format!("{} × {}", p.rows, p.blocks))]);
        kv(ui, &[("Stand length", format!("{:.1} m", p.l)), ("Depth / height", format!("{:.1} / {:.1} m", p.dd, p.height)), ("Rake", format!("{:.1}°", p.slope))]);
        kv(ui, &[("Aisle width", format!("{:.2} m", p.aisle)), ("Clearway", format!("{:.0} mm", p.clear * 1000.0)), ("Exits per stand", (p.voms + 2).to_string())]);
        note(ui, &format!(
            "{} stand{} of {} blocks, each {} rows × {} seats, with {} stepped aisles ({} step{} a row, walking speed × {:.2} from the SFPE stair table) and a {:.2} m gangway along the front. {}Required clearway {:.0} mm; each inner aisle serves {} people and clears {} in {} min at {} p/m/min.",
            p.s, if p.s > 1 { "s" } else { "" }, p.blocks, p.rows, p.n, p.blocks + 1, p.steps, if p.steps > 1 { "s" } else { "" }, p.frac, p.lateral,
            if p.seats > p.target { format!("Rounded up from {} to fill whole rows. ", sd::thousands(p.target)) } else { String::new() },
            p.need_clear * 1000.0, p.served, p.aisle_cap, o.flow_min, sd::FLOW_STEP
        ));
        for t in &p.notes {
            note(ui, t);
        }
        for t in &p.warn {
            warn(ui, t);
        }
        note(ui, "Rise per row 0.35 m is a starting value only: set it from the sightline design. Vomitories are modelled as exits at the front gangway; the stairs below them are not modelled.");
        if let Some(r) = sd::rule(&o.rule) {
            ui.label(RichText::new(format!("{}.", r.name)).strong());
            note(ui, &r.note());
        }
        ui.horizontal(|ui| {
            if ui.button("Generate (replaces the model)").clicked() {
                go = Some("gen");
            }
            if ui.button("Run the evacuation").clicked() {
                go = Some("run");
            }
        });
        note(ui, "[VERIFY] Not checked by AES against a held copy. Green Guide capacity: exit width × 82 people per metre per minute on the level (66 on steps) × 8 minutes; the emergency time is 8, 6 or 2.5 minutes for low, medium or high fire risk. Not covered: EN 13200-1 (not read: paid standard), entry through turnstiles, sightlines. Screening tool: not reviewed by a registered fire engineer.");
    });
    app.stadium.show_gen = open;
    match go {
        Some("gen") => generate(app, ctx),
        Some("run") => app.run(ctx),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use es_core::Model;

    fn input(t: f64, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.0, 880.0))),
            time: Some(t),
            events,
            ..Default::default()
        }
    }
    fn frame(app: &mut App, ctx: &egui::Context, t: &mut f64, events: Vec<egui::Event>) {
        *t += 0.05;
        let _ = ctx.run(input(*t, events), |ctx| {
            egui::SidePanel::right("side")
                .default_width(360.0)
                .show(ctx, |ui| panel(app, ui));
            gen_window(app, ctx);
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| canvas(app, ui));
        });
    }
    fn press(p: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }
    /// Drag from world point a to world point b on the canvas.
    fn drag(app: &mut App, ctx: &egui::Context, t: &mut f64, r: Rect, a: Pt, b: Pt) {
        let (sa, sb) = (app.stadium.cam.w2s(r, a), app.stadium.cam.w2s(r, b));
        frame(app, ctx, t, vec![egui::Event::PointerMoved(sa)]);
        frame(app, ctx, t, vec![press(sa, true)]);
        for k in 1..=4 {
            frame(
                app,
                ctx,
                t,
                vec![egui::Event::PointerMoved(sa + (sb - sa) * (k as f32 / 4.0))],
            );
        }
        frame(app, ctx, t, vec![press(sb, false)]);
    }
    fn click(app: &mut App, ctx: &egui::Context, t: &mut f64, s: Pos2) {
        frame(app, ctx, t, vec![egui::Event::PointerMoved(s)]);
        frame(app, ctx, t, vec![press(s, true)]);
        frame(app, ctx, t, vec![press(s, false)]);
        frame(app, ctx, t, vec![]);
    }
    /// A few frames so the side panel takes its width; then where the canvas is.
    fn canvas_rect(app: &mut App, ctx: &egui::Context, t: &mut f64) -> Rect {
        for _ in 0..4 {
            frame(app, ctx, t, vec![]);
        }
        app.stadium.rect
    }

    /// The Stadium sketch view driven as a person would: drag a field, drag a stand along its edge, switch a gate,
    /// build the model, run it, undo. No panics, and the numbers are the web app's.
    #[test]
    fn sketch_view_draws_builds_and_runs() {
        let ctx = egui::Context::default();
        let mut app = App::with_model(Model::from_json(crate::app::SAMPLE).unwrap(), "Sample");
        app.view = View::Stadium;
        let mut t = 0.0;
        let r = canvas_rect(&mut app, &ctx, &mut t);
        assert!(r.width() > 600.0);
        // the field: 40 x 20 m
        app.stadium.tool = SkTool::Field;
        drag(&mut app, &ctx, &mut t, r, [-20.0, -10.0], [20.0, 10.0]);
        let sk = sketch(&app);
        assert_eq!(
            sk.field,
            Some(Field {
                x0: -20.0,
                y0: -10.0,
                x1: 20.0,
                y1: 10.0
            }),
            "field as dragged"
        );
        let r = canvas_rect(&mut app, &ctx, &mut t);
        // a stand along the north edge, dragged
        app.stadium.tool = SkTool::Stand;
        drag(&mut app, &ctx, &mut t, r, [-20.0, -10.0], [20.0, -10.0]);
        let sk = sketch(&app);
        assert_eq!(sk.stands.len(), 1, "one stand drawn");
        assert_eq!(sk.stands[0].name, "North stand");
        assert_eq!(
            (sk.stands[0].a, sk.stands[0].b),
            ([-20.0, -10.0], [20.0, -10.0])
        );
        // 40 m of 28-seat bays at 1.2 m aisles: 2 blocks x 20 rows x 28 = 1,120 seats (web: floor((40-1.2)/15.2) = 2)
        let sm = sd::sketch_summary(&sk, None);
        assert_eq!((sm.stands[0].p.blocks, sm.seats, sm.exits), (2, 1120, 5));
        let r = canvas_rect(&mut app, &ctx, &mut t);
        // a second stand by two clicks, on the south edge: named for its side, seats away from the field
        let (a, b) = (
            app.stadium.cam.w2s(r, [20.0, 10.0]),
            app.stadium.cam.w2s(r, [-20.0, 10.0]),
        );
        click(&mut app, &ctx, &mut t, a);
        click(&mut app, &ctx, &mut t, b);
        let sk = sketch(&app);
        assert_eq!(sk.stands.len(), 2, "second stand by two clicks");
        assert_eq!(sk.stands[1].name, "South stand");
        let sm = sd::sketch_summary(&sk, None);
        assert!(
            sm.stands[1].f.v[1] > 0.99,
            "south stand's seats go south, away from the field"
        );
        assert!(sm.warn.is_empty(), "{:?}", sm.warn);
        let r = canvas_rect(&mut app, &ctx, &mut t);
        // gate tool: click the back of the first aisle of the north stand adds an exit there
        app.stadium.tool = SkTool::Gate;
        let s0 = &sm.stands[0];
        let back = app.stadium.cam.w2s(r, s0.f.at(s0.p.aisle / 2.0, s0.p.dd));
        click(&mut app, &ctx, &mut t, back);
        let sk = sketch(&app);
        assert_eq!(sk.stands[0].gates.top.get(&0), Some(&true));
        assert_eq!(sd::sketch_summary(&sk, None).exits, 11);
        let r = canvas_rect(&mut app, &ctx, &mut t);
        // select and delete the south stand
        app.stadium.tool = SkTool::Select;
        let s1 = &sm.stands[1];
        let mid = app.stadium.cam.w2s(r, s1.f.at(s1.p.l / 2.0, s1.p.dd / 2.0));
        click(&mut app, &ctx, &mut t, mid);
        assert_eq!(app.stadium.sel, Some(SkSel::Stand(sk.stands[1].id.clone())));
        let mut sk2 = sk.clone();
        remove_sel(&mut app, &mut sk2);
        assert_eq!(sketch(&app).stands.len(), 1);
        // build: rooms, doors, exits and seat rows replace the sample building; the sketch stays in the project
        let undo_depth = app.undo.len();
        build(&mut app, &ctx, false);
        assert_eq!(
            app.model.rooms.len(),
            1 + 3 + 2,
            "front gangway, 3 aisles, 2 blocks"
        );
        assert_eq!(app.model.obstacles.len(), 40, "20 seat rows in each block");
        assert_eq!(
            app.model
                .rooms
                .iter()
                .map(es_core::loads::room_load)
                .sum::<u32>(),
            1120
        );
        assert_eq!(app.model.exits.len(), 6);
        assert!(
            sd::sketch_of(&app.model).is_some() && app.view == View::View3d && !app.stadium.dirty
        );
        // the 3D view draws the raked stand
        let _ = ctx.run(input(t + 0.1, vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| crate::view3d::ui(&mut app, ui));
        });
        // saved and opened again: same sketch, same seats
        let again = Model::from_json(&app.model.to_project_json("t")).unwrap();
        assert_eq!(sd::sketch_of(&again), sd::sketch_of(&app.model));
        // undo brings the sample building back
        app.undo_once();
        assert_eq!(app.undo.len(), undo_depth);
        assert!(app.model.rooms.iter().all(|r| !sd::is_seat_block(r)) && app.model.rooms.len() > 6);
    }

    /// The web app's examples through the app's own buttons: the sketch example builds 5,060 people, the
    /// generator's example 10,040; a small stand built and run from the sketch view is seated and takes the web
    /// app's 294.4 s.
    #[test]
    fn examples_and_seated_run() {
        let ctx = egui::Context::default();
        let mut app = App::with_model(Model::from_json(crate::app::SAMPLE).unwrap(), "Sample");
        app.view = View::Stadium;
        let mut t = 0.0;
        load_example(&mut app, &ctx);
        frame(&mut app, &ctx, &mut t, vec![]);
        assert_eq!(sd::sketch_summary(&sketch(&app), None).seats, 5040);
        build(&mut app, &ctx, false);
        assert_eq!(
            app.model
                .rooms
                .iter()
                .map(es_core::loads::room_load)
                .sum::<u32>(),
            5060
        );
        assert_eq!(app.model.name, "Stadium sketch: 5,040 seats, 4 stands");
        load_generated_example(&mut app, &ctx);
        app.stadium.show_gen = true;
        frame(&mut app, &ctx, &mut t, vec![]);
        assert_eq!(app.model.name, "Stadium: 10,080 seats, 2 stands");
        assert_eq!(
            app.model
                .rooms
                .iter()
                .map(es_core::loads::room_load)
                .sum::<u32>(),
            10120
        );
        // one small stand, as in crates/engines/tests/data/stadium/sketch_small_run.json
        let mut st =
            sd::new_sketch_stand("FIFA", [-20.0, -10.0], [20.0, -10.0], "North stand", "s1");
        st.rows = 10;
        st.n = 20;
        st.wc = 2;
        st.comp = 2;
        let sk = Sketch {
            rule: "FIFA".into(),
            field: Some(Field {
                x0: -20.0,
                y0: -10.0,
                x1: 20.0,
                y1: 10.0,
            }),
            stands: vec![st],
        };
        let mut app = App::with_model(Model::from_json(crate::app::SAMPLE).unwrap(), "Sample");
        app.view = View::Stadium;
        commit(&mut app, &sk, true);
        build(&mut app, &ctx, true);
        let rs = app.agents.as_mut().expect("the run started");
        while rs.running {
            rs.tick(0.016);
        }
        let s = rs.sim.summary();
        assert_eq!((s.total, s.out), (604, 604));
        assert!(
            es_engines::seated::plain(&app.model),
            "a stadium built over the sample building is a plain model"
        );
        assert!(
            (s.time - 294.35).abs() < 0.05,
            "seated run {} s vs web 294.35 s",
            s.time
        );
    }
}
