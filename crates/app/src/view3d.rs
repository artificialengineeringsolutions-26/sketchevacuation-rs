//! 3D view: an orbiting parallel projection of every floor, with optional walls, obstructions and
//! furniture as solid shapes, stairs as sloped flights and exits as green panels.
use crate::app::{App, FURN};
use crate::plan::{triangulate, EXIT, STAIR};
use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke};
use es_core::{geom, Pt};

#[derive(Clone, Copy)]
pub struct Cam3 {
    pub yaw: f32,
    pub pitch: f32,
    pub k: f32,
    pub pan: [f32; 2],
    pub explode: f32,
    pub walls: f32,
    pub furniture_shapes: bool,
    /// people as 3D figures (else dots)
    pub figures: bool,
}
impl Default for Cam3 {
    fn default() -> Self {
        Cam3 {
            yaw: -0.6,
            pitch: 0.55,
            k: 6.0,
            pan: [0.0, 0.0],
            explode: 0.0,
            walls: 1.2,
            furniture_shapes: true,
            figures: true,
        }
    }
}

/// The most figures drawn at once; people beyond this are dots.
pub const FIGURE_MAX: usize = 1500;

struct Face {
    pts: Vec<Pos2>,
    /// Triangles of a non-convex face (drawn as one mesh); None for a convex face.
    tris: Option<Vec<[usize; 3]>>,
    depth: f32,
    fill: Color32,
    stroke: Stroke,
}

pub fn ui(app: &mut App, ui: &mut egui::Ui) {
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let r: Rect = resp.rect;
    painter.rect_filled(r, 0.0, Color32::from_rgb(236, 239, 243));
    let c3 = &mut app.cam3;
    if resp.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
        let d = resp.drag_delta();
        c3.yaw += d.x * 0.008;
        c3.pitch = (c3.pitch + d.y * 0.006).clamp(0.05, 1.55);
    } else if resp.dragged() {
        let d = resp.drag_delta();
        c3.pan[0] += d.x;
        c3.pan[1] += d.y;
    }
    if resp.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 {
            c3.k = (c3.k * (1.0 + s * 0.0015)).clamp(0.2, 300.0);
        }
    }
    let m = &app.model;
    // centre of the model
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for rm in &m.rooms {
        let q = geom::bounds(&rm.pts);
        b = [
            b[0].min(q[0]),
            b[1].min(q[1]),
            b[2].max(q[2]),
            b[3].max(q[3]),
        ];
    }
    if !b[0].is_finite() {
        b = [0.0, 0.0, 1.0, 1.0];
    }
    let top =
        m.floors.last().map(|f| f.z).unwrap_or(0.0) as f32 + m.floors.len() as f32 * c3.explode;
    let (mx, my, mz) = (
        ((b[0] + b[2]) / 2.0) as f32,
        ((b[1] + b[3]) / 2.0) as f32,
        top / 2.0,
    );
    let (cy, sy) = (c3.yaw.cos(), c3.yaw.sin());
    let (cp, sp) = (c3.pitch.cos(), c3.pitch.sin());
    let k = c3.k;
    let centre = r.center() + egui::Vec2::new(c3.pan[0], c3.pan[1]);
    let proj = |x: f64, y: f64, z: f32| -> (Pos2, f32) {
        let (x, y, z) = (x as f32 - mx, y as f32 - my, z - mz);
        let xr = x * cy - y * sy;
        let yr = x * sy + y * cy;
        let sx = xr;
        let syv = yr * sp - z * cp;
        let near = yr * cp + z * sp;
        (centre + egui::Vec2::new(sx * k, syv * k), near)
    };
    let fz = |i: usize| m.floors[i].z as f32 + i as f32 * c3.explode;
    let mut faces: Vec<Face> = vec![];
    let mut push =
        |pts3: &[(f64, f64, f32)], fill: Color32, stroke: Stroke, tris: Option<Vec<[usize; 3]>>| {
            let mut pts = vec![];
            let mut d = 0.0;
            for &(x, y, z) in pts3 {
                let (p, n) = proj(x, y, z);
                pts.push(p);
                d += n;
            }
            faces.push(Face {
                pts,
                tris,
                depth: d / pts3.len() as f32,
                fill,
                stroke,
            });
        };
    let fi = |id: &str| m.floor_index(id).unwrap_or(0);
    // stadium stands: raked aisles and seat blocks are drawn at their height
    let raked: Vec<usize> = (0..m.rooms.len())
        .filter(|i| es_core::stadium::has_rake(&m.rooms[*i]))
        .collect();
    let rake_at = |floor: &str, x: f64, y: f64, tol: f64| -> f32 {
        raked
            .iter()
            .map(|i| &m.rooms[*i])
            .filter(|rm| rm.floor == floor)
            .find(|rm| {
                let b = geom::bounds(&rm.pts);
                x >= b[0] - tol
                    && x <= b[2] + tol
                    && y >= b[1] - tol
                    && y <= b[3] + tol
                    && (tol > 0.0 || geom::point_in_poly(x, y, &rm.pts))
            })
            .map(|rm| es_core::stadium::rake_z(rm, x, y) as f32)
            .unwrap_or(0.0)
    };
    for rm in &m.rooms {
        let z = fz(fi(&rm.floor));
        if es_core::stadium::has_rake(rm) {
            let zr = |q: &Pt| z + es_core::stadium::rake_z(rm, q[0], q[1]) as f32;
            let p3: Vec<(f64, f64, f32)> = rm.pts.iter().map(|q| (q[0], q[1], zr(q))).collect();
            let block = rm.extra.get("stadium").and_then(|v| v.as_str()) == Some("block");
            push(
                &p3,
                if block {
                    Color32::from_rgba_unmultiplied(47, 111, 208, 46)
                } else {
                    Color32::from_rgba_unmultiplied(250, 250, 252, 200)
                },
                Stroke::NONE,
                Some(triangulate(&rm.pts)),
            );
            for i in 0..p3.len() {
                push(
                    &[p3[i], p3[(i + 1) % p3.len()]],
                    Color32::TRANSPARENT,
                    Stroke::new(0.8_f32, Color32::from_rgb(70, 110, 180)),
                    None,
                );
            }
            continue;
        }
        {
            let p3: Vec<(f64, f64, f32)> = rm.pts.iter().map(|q| (q[0], q[1], z)).collect();
            push(
                &p3,
                Color32::from_rgba_premultiplied(26, 38, 58, 46),
                Stroke::NONE,
                Some(triangulate(&rm.pts)),
            );
        }
        let n = rm.pts.len();
        for i in 0..n {
            let (a, bb) = (rm.pts[i], rm.pts[(i + 1) % n]);
            if c3.walls > 0.01 {
                push(
                    &[
                        (a[0], a[1], z),
                        (bb[0], bb[1], z),
                        (bb[0], bb[1], z + c3.walls),
                        (a[0], a[1], z + c3.walls),
                    ],
                    Color32::from_rgba_unmultiplied(90, 100, 115, 40),
                    Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(60, 70, 80, 90)),
                    None,
                );
            } else {
                push(
                    &[(a[0], a[1], z), (bb[0], bb[1], z)],
                    Color32::TRANSPARENT,
                    Stroke::new(0.8_f32, Color32::from_rgb(70, 110, 180)),
                    None,
                );
            }
        }
    }
    for o in &m.obstacles {
        let z = fz(fi(&o.floor));
        let kind = o.kind.as_deref().unwrap_or("");
        let f = FURN.iter().find(|f| f.0 == kind);
        let col = f.map(|f| f.5).unwrap_or(crate::plan::OBST);
        let h = o.h.unwrap_or(f.map(|f| f.4).unwrap_or(1.0)) as f32;
        // a seat row sits on its step of the rake
        let z = z + o.extra.get("z0").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        for (pts, z0, z1) in crate::app::shape3d(kind, &o.pts, h, c3.furniture_shapes) {
            prism(&mut push, &pts, z + z0, z + z1, col);
        }
    }
    for l in &m.links {
        let (za, zb) = (fz(fi(&l.floor_a)), fz(fi(&l.floor_b)));
        let run = geom::len(l.a, l.b).max(0.01);
        let (ux, uy) = ((l.b[0] - l.a[0]) / run, (l.b[1] - l.a[1]) / run);
        let (px, py) = (-uy * l.width / 2.0, ux * l.width / 2.0);
        push(
            &[
                (l.a[0] + px, l.a[1] + py, za),
                (l.b[0] + px, l.b[1] + py, zb),
                (l.b[0] - px, l.b[1] - py, zb),
                (l.a[0] - px, l.a[1] - py, za),
            ],
            STAIR.gamma_multiply(0.7),
            Stroke::new(0.8_f32, STAIR),
            None,
        );
    }
    for e in &m.exits {
        let z = fz(fi(&e.floor))
            + rake_at(
                &e.floor,
                (e.a[0] + e.b[0]) / 2.0,
                (e.a[1] + e.b[1]) / 2.0,
                0.06,
            );
        push(
            &[
                (e.a[0], e.a[1], z),
                (e.b[0], e.b[1], z),
                (e.b[0], e.b[1], z + 2.1),
                (e.a[0], e.a[1], z + 2.1),
            ],
            EXIT.gamma_multiply(0.8),
            Stroke::new(1.0_f32, EXIT),
            None,
        );
    }
    if let Some(rs) = &app.agents {
        let w = (0.4 * k).clamp(1.5, 8.0);
        // figures where a person is big enough on screen to read (13 px, as the web app), and not more than
        // FIGURE_MAX of them; everyone else is a dot
        let figs = c3.figures && 1.72 * k >= 13.0;
        let kinds: Vec<String> = m.profiles.iter().map(crate::figures::kind_of).collect();
        let n_people = rs.sim.n;
        let mut drawn = 0usize;
        for d in rs.dots() {
            if d.floor >= m.floors.len() {
                continue;
            }
            let mut z = fz(d.floor);
            if !raked.is_empty() {
                z += rake_at(&m.floors[d.floor].id, d.x as f64, d.y as f64, 0.0);
            }
            let col = crate::run::dot_colour(d.frac);
            if figs {
                // keep each person's heading and stride going even when they are drawn as a dot
                let (psi, ph, amp) = app.fig.update(n_people, d.ix, d.x, d.y);
                let on_screen = r.expand(40.0).contains(proj(d.x as f64, d.y as f64, z).0);
                if drawn < FIGURE_MAX && on_screen {
                    drawn += 1;
                    let pi = rs.sim.prof.get(d.ix).copied().unwrap_or(0).max(0) as usize;
                    let kind = kinds.get(pi).map(|s| s.as_str()).unwrap_or("adult");
                    let prims = crate::figures::build(kind, col, ph, amp);
                    for piece in crate::figures::place(&prims, (d.x as f64, d.y as f64, z), psi) {
                        match piece {
                            crate::figures::Piece::Face(q, c) => push(&q, c, Stroke::NONE, None),
                            crate::figures::Piece::Line(q, wd, c) => {
                                push(&q, c, Stroke::new((wd * k).max(1.0), c), None)
                            }
                        }
                    }
                    continue;
                }
            }
            push(
                &[
                    (d.x as f64, d.y as f64, z + 0.15),
                    (d.x as f64, d.y as f64, z + 1.6),
                ],
                col,
                Stroke::new(w, col),
                None,
            );
        }
    }
    faces.sort_by(|a, b| {
        a.depth
            .partial_cmp(&b.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for f in faces {
        if let Some(tris) = &f.tris {
            let mut mesh = egui::Mesh::default();
            for p in &f.pts {
                mesh.colored_vertex(*p, f.fill);
            }
            for t in tris {
                mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
            }
            painter.add(Shape::mesh(mesh));
        } else if f.pts.len() == 2 {
            painter.line_segment([f.pts[0], f.pts[1]], f.stroke);
        } else {
            painter.add(Shape::convex_polygon(f.pts, f.fill, f.stroke));
        }
    }
    for (i, f) in m.floors.iter().enumerate() {
        painter.text(
            r.left_top() + egui::Vec2::new(10.0, 10.0 + 15.0 * (m.floors.len() - 1 - i) as f32),
            egui::Align2::LEFT_TOP,
            format!("{} · RL {:.2} m", f.name, f.z),
            egui::FontId::monospace(11.0),
            Color32::from_gray(70),
        );
    }
    painter.text(
        r.left_bottom() + egui::Vec2::new(10.0, -10.0),
        egui::Align2::LEFT_BOTTOM,
        "Drag to orbit · Shift-drag or right-drag to pan · wheel to zoom",
        egui::FontId::proportional(12.0),
        Color32::from_gray(90),
    );
}

fn prism(
    push: &mut impl FnMut(&[(f64, f64, f32)], Color32, Stroke, Option<Vec<[usize; 3]>>),
    pts: &[Pt],
    z0: f32,
    z1: f32,
    col: Color32,
) {
    let n = pts.len();
    let top: Vec<(f64, f64, f32)> = pts.iter().map(|q| (q[0], q[1], z1)).collect();
    push(
        &top,
        col,
        Stroke::new(0.5_f32, Color32::from_black_alpha(60)),
        Some(triangulate(pts)),
    );
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        push(
            &[
                (a[0], a[1], z0),
                (b[0], b[1], z0),
                (b[0], b[1], z1),
                (a[0], a[1], z1),
            ],
            col.gamma_multiply(0.7),
            Stroke::new(0.5_f32, Color32::from_black_alpha(60)),
            None,
        );
    }
}
