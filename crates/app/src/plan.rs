//! The 2D plan: drawing the floor and the editing tools (select, rooms, doors, exits, stairs, obstructions,
//! furniture and walls), with pan and zoom.
use crate::app::{App, Sel, Tool, FURN};
use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use es_core::{geom, loads, Pt};

pub const ROOM: Color32 = Color32::from_rgb(47, 111, 208);
pub const DOOR: Color32 = Color32::from_rgb(214, 120, 0);
pub const EXIT: Color32 = Color32::from_rgb(20, 140, 70);
pub const STAIR: Color32 = Color32::from_rgb(122, 75, 194);
pub const OBST: Color32 = Color32::from_rgb(120, 126, 136);
pub const SEL: Color32 = Color32::from_rgb(230, 60, 60);

#[derive(Clone, Copy)]
pub struct Cam {
    pub cx: f32,
    pub cy: f32,
    /// pixels per metre
    pub k: f32,
    pub fitted: bool,
}
impl Default for Cam {
    fn default() -> Self {
        Cam {
            cx: 0.0,
            cy: 0.0,
            k: 12.0,
            fitted: false,
        }
    }
}
impl Cam {
    pub fn w2s(&self, r: Rect, p: Pt) -> Pos2 {
        Pos2::new(
            r.center().x + (p[0] as f32 - self.cx) * self.k,
            r.center().y + (p[1] as f32 - self.cy) * self.k,
        )
    }
    pub fn s2w(&self, r: Rect, s: Pos2) -> Pt {
        [
            ((s.x - r.center().x) / self.k + self.cx) as f64,
            ((s.y - r.center().y) / self.k + self.cy) as f64,
        ]
    }
}

/// Ear-clipping triangulation of a simple polygon (no holes).
pub fn triangulate(p: &[Pt]) -> Vec<[usize; 3]> {
    let n = p.len();
    if n < 3 {
        return vec![];
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let area: f64 = (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum();
    if area < 0.0 {
        idx.reverse();
    }
    let cross = |a: Pt, b: Pt, c: Pt| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut out = vec![];
    let mut guard = 0;
    while idx.len() > 3 && guard < 10 * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (p[ia], p[ib], p[ic]);
            if cross(a, b, c) <= 1e-12 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                j != ia
                    && j != ib
                    && j != ic
                    && cross(a, b, p[j]) >= 0.0
                    && cross(b, c, p[j]) >= 0.0
                    && cross(c, a, p[j]) >= 0.0
            });
            if inside {
                continue;
            }
            out.push([ia, ib, ic]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Fill a polygon as one mesh (no seams between its triangles).
pub fn fill_poly(painter: &egui::Painter, pts: &[Pos2], wpts: &[Pt], col: Color32) {
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, col);
    }
    for t in triangulate(wpts) {
        mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
    }
    painter.add(Shape::mesh(mesh));
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

pub fn fit(app: &mut App, r: Rect) {
    let fid = app.model.floors[app.floor].id.clone();
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    fn grow(b: &mut [f64; 4], p: &Pt) {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    for rm in app.model.rooms.iter().filter(|q| q.floor == fid) {
        rm.pts.iter().for_each(|p| grow(&mut b, p));
    }
    if !b[0].is_finite() {
        for rm in &app.model.rooms {
            rm.pts.iter().for_each(|p| grow(&mut b, p));
        }
    }
    if !b[0].is_finite() {
        b = [-10.0, -10.0, 10.0, 10.0];
    }
    let (w, h) = ((b[2] - b[0]).max(1.0) as f32, (b[3] - b[1]).max(1.0) as f32);
    app.cam.k = ((r.width() - 80.0) / w)
        .min((r.height() - 80.0) / h)
        .clamp(0.5, 400.0);
    app.cam.cx = ((b[0] + b[2]) / 2.0) as f32;
    app.cam.cy = ((b[1] + b[3]) / 2.0) as f32;
    app.cam.fitted = true;
}

/// Snap to a room corner within 10 px, otherwise to a 0.05 m grid (Shift: no snap).
fn snap(app: &App, r: Rect, s: Pos2, shift: bool) -> Pt {
    let w = app.cam.s2w(r, s);
    if shift {
        return w;
    }
    let fid = &app.model.floors[app.floor].id;
    let tol = 10.0 / app.cam.k as f64;
    let mut best: Option<(f64, Pt)> = None;
    for p in app
        .model
        .rooms
        .iter()
        .filter(|q| &q.floor == fid)
        .flat_map(|q| q.pts.iter())
    {
        let d = geom::len(*p, w);
        if d < tol && best.map_or(true, |(bd, _)| d < bd) {
            best = Some((d, *p));
        }
    }
    if let Some((_, p)) = best {
        return p;
    }
    let g = 0.05;
    [(w[0] / g).round() * g, (w[1] / g).round() * g]
}

pub fn hit(app: &App, w: Pt) -> Option<Sel> {
    let fid = &app.model.floors[app.floor].id;
    let tol = 8.0 / app.cam.k as f64;
    // placed people first: they sit on top of everything
    let mut near: Option<(usize, f64)> = None;
    for (i, p) in es_core::people::list(&app.model).iter().enumerate() {
        let d = (p.1 - w[0]).hypot(p.2 - w[1]);
        if &p.0 == fid && d < tol.max(0.23) && near.is_none_or(|b| d < b.1) {
            near = Some((i, d));
        }
    }
    if let Some((i, _)) = near {
        return Some(Sel::Person(i));
    }
    let m = &app.model;
    for (i, e) in m.exits.iter().enumerate() {
        if &e.floor == fid && seg_dist(w, e.a, e.b) < tol {
            return Some(Sel::Exit(i));
        }
    }
    for (i, d) in m.doors.iter().enumerate() {
        if &d.floor == fid && seg_dist(w, d.a, d.b) < tol {
            return Some(Sel::Door(i));
        }
    }
    for (i, l) in m.links.iter().enumerate() {
        if (&l.floor_a == fid || &l.floor_b == fid)
            && seg_dist(w, l.a, l.b) < (l.width / 2.0).max(tol)
        {
            return Some(Sel::Link(i));
        }
    }
    for (i, o) in m.obstacles.iter().enumerate().rev() {
        if &o.floor == fid && geom::point_in_poly(w[0], w[1], &o.pts) {
            return Some(Sel::Obstacle(i));
        }
    }
    let mut best: Option<(usize, f64)> = None;
    for (i, rm) in m.rooms.iter().enumerate() {
        if &rm.floor == fid && geom::point_in_poly(w[0], w[1], &rm.pts) {
            let a = geom::area(&rm.pts);
            if best.map_or(true, |(_, b)| a < b) {
                best = Some((i, a));
            }
        }
    }
    best.map(|(i, _)| Sel::Room(i))
}

pub fn ui(app: &mut App, ui: &mut egui::Ui) {
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let r = resp.rect;
    if !app.cam.fitted {
        fit(app, r);
    }
    painter.rect_filled(r, 0.0, Color32::from_rgb(246, 247, 249));
    // grid
    let step = if app.cam.k > 30.0 {
        1.0
    } else if app.cam.k > 6.0 {
        5.0
    } else {
        20.0
    };
    let tl = app.cam.s2w(r, r.min);
    let br = app.cam.s2w(r, r.max);
    let mut x = (tl[0] / step).floor() * step;
    while x <= br[0] {
        let s = app.cam.w2s(r, [x, 0.0]).x;
        painter.line_segment(
            [Pos2::new(s, r.top()), Pos2::new(s, r.bottom())],
            Stroke::new(1.0_f32, Color32::from_gray(232)),
        );
        x += step;
    }
    let mut y = (tl[1] / step).floor() * step;
    while y <= br[1] {
        let s = app.cam.w2s(r, [0.0, y]).y;
        painter.line_segment(
            [Pos2::new(r.left(), s), Pos2::new(r.right(), s)],
            Stroke::new(1.0_f32, Color32::from_gray(232)),
        );
        y += step;
    }

    // input: zoom about the pointer, pan with right or middle drag (or drag on empty space with Select)
    let hover = resp.hover_pos();
    if let Some(hp) = hover {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let w0 = app.cam.s2w(r, hp);
            app.cam.k = (app.cam.k * (1.0 + scroll * 0.0015)).clamp(0.3, 600.0);
            let w1 = app.cam.s2w(r, hp);
            app.cam.cx += (w0[0] - w1[0]) as f32;
            app.cam.cy += (w0[1] - w1[1]) as f32;
        }
    }
    let shift = ui.input(|i| i.modifiers.shift);
    if resp.dragged_by(egui::PointerButton::Secondary)
        || resp.dragged_by(egui::PointerButton::Middle)
        || (resp.dragged_by(egui::PointerButton::Primary)
            && app.tool == Tool::Select
            && app.drag_obj.is_none())
    {
        if app.drag_obj.is_none() {
            let d: Vec2 = resp.drag_delta();
            app.cam.cx -= d.x / app.cam.k;
            app.cam.cy -= d.y / app.cam.k;
        }
    }

    let fid = app.model.floors[app.floor].id.clone();
    let m = &app.model;
    let cam = app.cam;
    let ws = |p: &Pt| cam.w2s(r, *p);
    let sel = app.sel;
    // floor below, faint, to trace stairs and cores
    if app.floor > 0 {
        let below = &m.floors[app.floor - 1].id;
        for rm in m.rooms.iter().filter(|q| &q.floor == below) {
            let pts: Vec<Pos2> = rm.pts.iter().map(ws).collect();
            painter.add(Shape::closed_line(
                pts,
                Stroke::new(1.0_f32, Color32::from_gray(205)),
            ));
        }
    }
    for (i, rm) in m.rooms.iter().enumerate().filter(|(_, q)| q.floor == fid) {
        let pts: Vec<Pos2> = rm.pts.iter().map(ws).collect();
        let on = sel == Some(Sel::Room(i));
        fill_poly(
            &painter,
            &pts,
            &rm.pts,
            if on {
                Color32::from_rgb(205, 222, 247)
            } else {
                Color32::from_rgb(234, 241, 251)
            },
        );
        painter.add(Shape::closed_line(
            pts,
            Stroke::new(
                if on { 2.4_f32 } else { 1.3_f32 },
                if on { SEL } else { ROOM },
            ),
        ));
        if app.labels {
            let c = ws(&geom::centroid(&rm.pts));
            let n = loads::room_load(rm);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                format!("{}\n{:.0} m² · {}p", rm.name, geom::area(&rm.pts), n),
                egui::FontId::proportional(11.0),
                Color32::from_gray(60),
            );
        }
    }
    for (i, o) in m
        .obstacles
        .iter()
        .enumerate()
        .filter(|(_, q)| q.floor == fid)
    {
        let pts: Vec<Pos2> = o.pts.iter().map(ws).collect();
        let on = sel == Some(Sel::Obstacle(i));
        let col = o
            .kind
            .as_deref()
            .and_then(|k| FURN.iter().find(|f| f.0 == k))
            .map(|f| f.5)
            .unwrap_or(OBST);
        fill_poly(&painter, &pts, &o.pts, col.gamma_multiply(0.75));
        painter.add(Shape::closed_line(
            pts,
            Stroke::new(
                if on { 2.2_f32 } else { 1.0_f32 },
                if on { SEL } else { Color32::from_gray(80) },
            ),
        ));
    }
    for (i, l) in m.links.iter().enumerate() {
        let here_a = l.floor_a == fid;
        let here_b = l.floor_b == fid;
        if !here_a && !here_b {
            continue;
        }
        let run = geom::len(l.a, l.b).max(0.01);
        let (ux, uy) = ((l.b[0] - l.a[0]) / run, (l.b[1] - l.a[1]) / run);
        let (px, py) = (-uy * l.width / 2.0, ux * l.width / 2.0);
        let c = [
            [l.a[0] + px, l.a[1] + py],
            [l.b[0] + px, l.b[1] + py],
            [l.b[0] - px, l.b[1] - py],
            [l.a[0] - px, l.a[1] - py],
        ];
        let pts: Vec<Pos2> = c.iter().map(ws).collect();
        let on = sel == Some(Sel::Link(i));
        painter.add(Shape::convex_polygon(
            pts.clone(),
            STAIR.gamma_multiply(if here_a { 0.25 } else { 0.12 }),
            Stroke::new(
                if on { 2.4_f32 } else { 1.2_f32 },
                if on { SEL } else { STAIR },
            ),
        ));
        let a = ws(&l.a);
        let b = ws(&l.b);
        painter.arrow(a, (b - a) * 0.9, Stroke::new(1.2_f32, STAIR));
    }
    for (i, d) in m.doors.iter().enumerate().filter(|(_, q)| q.floor == fid) {
        let on = sel == Some(Sel::Door(i));
        painter.line_segment(
            [ws(&d.a), ws(&d.b)],
            Stroke::new(
                if on { 6.0_f32 } else { 4.0_f32 },
                if on { SEL } else { DOOR },
            ),
        );
    }
    for (i, e) in m.exits.iter().enumerate().filter(|(_, q)| q.floor == fid) {
        let on = sel == Some(Sel::Exit(i));
        painter.line_segment(
            [ws(&e.a), ws(&e.b)],
            Stroke::new(
                if on { 7.0_f32 } else { 5.0_f32 },
                if on { SEL } else { EXIT },
            ),
        );
        if app.labels {
            painter.text(
                ws(&geom::mid(e.a, e.b)) + Vec2::new(0.0, -10.0),
                egui::Align2::CENTER_BOTTOM,
                &e.name,
                egui::FontId::monospace(10.0),
                EXIT,
            );
        }
    }

    // tools
    let pointer = hover.map(|h| snap(app, r, h, shift));
    if let Some(p) = pointer {
        app.cursor = p;
    }
    let clicked = resp.clicked_by(egui::PointerButton::Primary);
    // a point asked for by a Set-up screen
    if app.pick.is_some() {
        painter.text(
            r.left_top() + Vec2::new(10.0, 8.0),
            egui::Align2::LEFT_TOP,
            "Click the plan to set the point. Esc cancels.",
            egui::FontId::proportional(13.0),
            Color32::from_rgb(170, 90, 0),
        );
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            app.pick = None;
        } else if clicked {
            if let (Some(pk), Some(p)) = (app.pick.take(), pointer) {
                crate::setup::apply_pick(app, pk, p);
            }
            return;
        }
    }
    // people placed one by one, in their profile's colour (not while a run is shown)
    if app.agents.is_none() {
        let rad = (0.23 * app.cam.k).clamp(3.0, 10.0);
        let cur = app.model.floors[app.floor].id.clone();
        for (i, p) in es_core::people::list(&app.model)
            .iter()
            .enumerate()
            .filter(|(_, p)| p.0 == cur)
        {
            let col = app
                .model
                .profiles
                .iter()
                .find(|q| q.id == p.3)
                .or(app.model.profiles.first())
                .and_then(|q| q.extra.get("color"))
                .and_then(|v| v.as_str())
                .and_then(|h| Color32::from_hex(h).ok())
                .unwrap_or(SEL);
            let c = app.cam.w2s(r, [p.1, p.2]);
            let on = app.sel == Some(Sel::Person(i));
            painter.circle(
                c,
                rad,
                col,
                Stroke::new(
                    if on { 2.6_f32 } else { 1.2_f32 },
                    if on {
                        SEL
                    } else {
                        Color32::from_rgb(40, 40, 40)
                    },
                ),
            );
            if on {
                painter.circle_stroke(c, rad + 4.0, Stroke::new(2.0_f32, SEL.gamma_multiply(0.45)));
            }
        }
    }
    match app.tool {
        Tool::Select => {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(hp) = resp.interact_pointer_pos() {
                    let w = app.cam.s2w(r, hp);
                    if let Some(s) = hit(app, w) {
                        if Some(s) == app.sel {
                            app.push_undo();
                            app.drag_obj = Some((s, w));
                        }
                    }
                }
            }
            if let (Some((s, w0)), Some(hp)) = (app.drag_obj, resp.interact_pointer_pos()) {
                if resp.dragged_by(egui::PointerButton::Primary) {
                    let w = snap(app, r, hp, shift);
                    let w0s = [(w0[0] / 0.05).round() * 0.05, (w0[1] / 0.05).round() * 0.05];
                    let (dx, dy) = (w[0] - w0s[0], w[1] - w0s[1]);
                    if dx != 0.0 || dy != 0.0 {
                        app.move_sel(s, dx, dy);
                        app.drag_obj = Some((s, [w0s[0] + dx, w0s[1] + dy]));
                    }
                }
            }
            if resp.drag_stopped() {
                app.drag_obj = None;
            }
            if clicked {
                if let Some(hp) = resp.interact_pointer_pos() {
                    app.sel = hit(app, app.cam.s2w(r, hp));
                    app.side = crate::app::Side::Props;
                }
            }
        }
        Tool::Room | Tool::Obstruction => {
            if clicked {
                if let Some(p) = pointer {
                    if app.draft.len() >= 3
                        && (app.cam.w2s(r, app.draft[0]) - app.cam.w2s(r, p)).length() < 12.0
                    {
                        app.finish_poly();
                    } else {
                        app.draft.push(p);
                    }
                }
            }
        }
        Tool::Door | Tool::Exit | Tool::Wall | Tool::Stair => {
            if clicked {
                if let Some(p) = pointer {
                    if app.draft.is_empty() {
                        app.draft.push(p);
                    } else {
                        let a = app.draft[0];
                        if geom::len(a, p) > 0.1 {
                            app.finish_two(a, p);
                        }
                    }
                }
            }
        }
        Tool::People => {
            if clicked {
                if let Some(p) = pointer {
                    let before = app.model.clone();
                    let fid = app.model.floors[app.floor].id.clone();
                    let (n, gap, prof) = (app.ppl_n, app.ppl_gap, app.ppl_prof.clone());
                    let msg = match es_core::people::place(&mut app.model, &fid, p, n, gap, &prof) {
                        Ok((k, room)) => {
                            app.undo.push(before);
                            app.redo.clear();
                            app.result = None;
                            if k < n {
                                format!("Placed {k} of {n} (no more room there) in {room}.")
                            } else {
                                format!("Placed {k} in {room}.")
                            }
                        }
                        Err(e) => e,
                    };
                    app.toast = Some((msg, ui.input(|i| i.time) + 4.0));
                }
            }
        }
        Tool::Furniture => {
            if clicked {
                if let Some(p) = pointer {
                    app.place_furniture(p);
                }
            }
            if let Some(p) = pointer {
                let rc = crate::app::furn_rect(app.furn, p, app.furn_rot);
                let pts: Vec<Pos2> = rc.iter().map(|q| app.cam.w2s(r, *q)).collect();
                painter.add(Shape::convex_polygon(
                    pts,
                    FURN[app.furn].5.gamma_multiply(0.35),
                    Stroke::new(1.5_f32, SEL),
                ));
            }
        }
    }
    // the draft
    if !app.draft.is_empty() {
        let mut pts: Vec<Pos2> = app.draft.iter().map(|p| app.cam.w2s(r, *p)).collect();
        if let Some(p) = pointer {
            pts.push(app.cam.w2s(r, p));
            let last = app.draft[app.draft.len() - 1];
            painter.text(
                app.cam.w2s(r, p) + Vec2::new(12.0, -12.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{:.2} m", geom::len(last, p)),
                egui::FontId::monospace(12.0),
                Color32::from_gray(40),
            );
        }
        painter.add(Shape::line(pts, Stroke::new(2.0_f32, SEL)));
        for p in &app.draft {
            painter.circle_filled(app.cam.w2s(r, *p), 3.5, SEL);
        }
    }
    // DXF drawings placed on this floor, under everything traced over them
    for d in app.model.floors[app.floor]
        .extra
        .get("drawings")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        if d.get("kind").and_then(|v| v.as_str()) != Some("dxf")
            || d.get("hidden").and_then(|v| v.as_bool()) == Some(true)
        {
            continue;
        }
        let f = |k: &str, def: f64| d.get(k).and_then(|v| v.as_f64()).unwrap_or(def);
        let (dx, dy, k) = (f("x", 0.0), f("y", 0.0), f("k", 1.0));
        let off: Vec<&str> = d
            .get("off")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .collect();
        let st = Stroke::new(1.0_f32, Color32::from_gray(150));
        for p in d
            .get("paths")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if off.contains(&p.get("layer").and_then(|v| v.as_str()).unwrap_or("0")) {
                continue;
            }
            let mut pts: Vec<Pos2> = p
                .get("pts")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|q| {
                    Some(app.cam.w2s(
                        r,
                        [dx + q.get(0)?.as_f64()? * k, dy + q.get(1)?.as_f64()? * k],
                    ))
                })
                .collect();
            if pts.len() < 2 || !pts.iter().any(|q| r.expand(50.0).contains(*q)) {
                continue;
            }
            if p.get("closed").and_then(|v| v.as_bool()) == Some(true) {
                pts.push(pts[0]);
            }
            painter.add(Shape::line(pts, st));
        }
    }
    // queues, places and triggers
    {
        let fid = app.model.floors[app.floor].id.as_str();
        let ws2 = |p: Pt| app.cam.w2s(r, p);
        let on = |v: &serde_json::Value| v.get("floor").and_then(|f| f.as_str()) == Some(fid);
        let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let teal = Color32::from_rgb(15, 123, 108);
        for q in app
            .model
            .extra
            .get("queues")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if !on(q) {
                continue;
            }
            let path: Vec<Pos2> = q
                .get("path")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|p| Some(ws2([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?])))
                .collect();
            if path.len() > 1 {
                painter.add(Shape::dashed_line(
                    &path,
                    Stroke::new(1.5_f32, teal),
                    5.0,
                    4.0,
                ));
            }
            for (k, p) in path.iter().enumerate() {
                painter.circle_filled(*p, if k == 0 { 4.0 } else { 2.5 }, teal);
            }
            let mut lab = path.first().copied();
            for sv in q
                .get("services")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                let p = ws2([num(sv, "x"), num(sv, "y")]);
                painter.rect_filled(Rect::from_center_size(p, Vec2::splat(10.0)), 0.0, teal);
                lab = Some(p);
            }
            if let Some(p) = lab {
                painter.text(
                    p + Vec2::new(8.0, -7.0),
                    egui::Align2::LEFT_BOTTOM,
                    q.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                    egui::FontId::proportional(11.0),
                    Color32::from_gray(40),
                );
            }
        }
        for (k, p) in app
            .model
            .extra
            .get("places")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .enumerate()
        {
            if k > 6000 || !on(p) {
                continue;
            }
            painter.circle_stroke(
                ws2([num(p, "x"), num(p, "y")]),
                3.0,
                Stroke::new(1.0_f32, Color32::from_rgb(91, 107, 140)),
            );
        }
        let amber = Color32::from_rgb(176, 96, 0);
        for t in app
            .model
            .extra
            .get("triggers")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if !on(t) {
                continue;
            }
            let p = ws2([num(t, "x"), num(t, "y")]);
            if t.get("aware").and_then(|v| v.as_str()).unwrap_or("near") == "near" {
                painter.circle_stroke(
                    p,
                    num(t, "r") as f32 * app.cam.k,
                    Stroke::new(1.0_f32, amber.gamma_multiply(0.55)),
                );
            }
            painter.add(Shape::convex_polygon(
                vec![
                    p + Vec2::new(0.0, -8.0),
                    p + Vec2::new(7.0, 5.0),
                    p + Vec2::new(-7.0, 5.0),
                ],
                amber,
                Stroke::NONE,
            ));
            painter.text(
                p + Vec2::new(9.0, 4.0),
                egui::Align2::LEFT_CENTER,
                t.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                egui::FontId::proportional(11.0),
                Color32::from_gray(40),
            );
        }
        for b in app
            .model
            .extra
            .get("behaviours")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            for st in b
                .get("steps")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if st.get("t").and_then(|v| v.as_str()) != Some("point") || !on(st) {
                    continue;
                }
                let p = ws2([num(st, "x"), num(st, "y")]);
                let s = Stroke::new(1.5_f32, Color32::from_gray(40));
                painter.line_segment([p + Vec2::new(-5.0, -5.0), p + Vec2::new(5.0, 5.0)], s);
                painter.line_segment([p + Vec2::new(5.0, -5.0), p + Vec2::new(-5.0, 5.0)], s);
            }
        }
    }
    // people from an agent run
    if let Some(rs) = &app.agents {
        let rad = (0.23 * app.cam.k).clamp(1.5, 9.0);
        for d in rs.dots() {
            if d.floor != app.floor {
                continue;
            }
            let p = app.cam.w2s(r, [d.x as f64, d.y as f64]);
            if !r.contains(p) {
                continue;
            }
            painter.circle(
                p,
                rad,
                crate::run::dot_colour(d.frac),
                Stroke::new(0.6_f32, Color32::from_gray(30)),
            );
        }
    }
    if resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if app.draft.len() >= 3 && matches!(app.tool, Tool::Room | Tool::Obstruction) {
            app.finish_poly();
        }
        app.draft.clear();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) && app.draft.len() >= 3 {
        app.finish_poly();
    }
    // scale bar
    let bar_m = if app.cam.k > 40.0 {
        1.0
    } else if app.cam.k > 8.0 {
        5.0
    } else {
        20.0
    };
    let p0 = Pos2::new(r.left() + 16.0, r.bottom() - 16.0);
    painter.line_segment(
        [p0, p0 + Vec2::new(bar_m as f32 * app.cam.k, 0.0)],
        Stroke::new(2.0_f32, Color32::from_gray(60)),
    );
    painter.text(
        p0 + Vec2::new(bar_m as f32 * app.cam.k + 6.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("{bar_m} m"),
        egui::FontId::monospace(11.0),
        Color32::from_gray(60),
    );
}
