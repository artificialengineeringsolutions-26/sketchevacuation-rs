//! 3D figures: people drawn in the 3D view as simple symbolic figures (walkers, wheelchair users, patients in
//! beds and so on) instead of dots. Visual only: nothing here is read by an engine.
//!
//! The kinds, their heights and the rule that picks a kind from a profile are the web app's (`figures.js`); the
//! table in `data/figure_kinds_web.json` is written from the web app's code by `tools/figure_kinds.js`. The
//! shapes are AES's own plain blocks and limbs, drawn for this app; they are simpler than the web app's.
use egui::Color32;
use es_core::Profile;
use serde_json::Value;
use std::sync::OnceLock;

const WEB: &str = include_str!("data/figure_kinds_web.json");
fn web() -> &'static Value {
    static V: OnceLock<Value> = OnceLock::new();
    V.get_or_init(|| serde_json::from_str(WEB).unwrap_or(Value::Null))
}
/// (key, name) of every kind, in the web app's order.
pub fn kinds() -> Vec<(String, String)> {
    web()["kinds"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|k| {
                    (
                        k[0].as_str().unwrap_or("").to_string(),
                        k[1].as_str().unwrap_or("").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}
/// Standing height of a kind, m (a bed is its drip stand).
pub fn height(kind: &str) -> f32 {
    web()["height"]
        .get(kind)
        .and_then(|v| v.as_f64())
        .unwrap_or(1.72) as f32
}

/// The figure a profile is drawn as: its own `figure` if that is a known kind, else guessed from its name
/// (the web app's `kindOf`).
pub fn kind_of(p: &Profile) -> String {
    let own = p.extra.get("figure").and_then(|v| v.as_str()).unwrap_or("");
    if !own.is_empty() && kinds().iter().any(|k| k.0 == own) {
        return own.into();
    }
    let n = p.name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let k = if has(&["wheel"]) {
        "wheelchair"
    } else if has(&["bed", "trolley"]) {
        "patient"
    } else if has(&["patient"]) {
        "patientwalk"
    } else if has(&["child"]) {
        "child"
    } else if has(&["youth", "teen", "student", "school"]) {
        "youth"
    } else if has(&["older", "elder", "senior"]) {
        "older"
    } else if has(&["aid", "walker", "cane", "frame"]) {
        "aid"
    } else if has(&["maint", "contract", "trade"]) {
        "maintenance"
    } else if has(&["staff", "employee", "worker", "warden"]) {
        "staff"
    } else {
        "adult"
    };
    k.into()
}

/// One part of a figure, in the figure's own frame: x forward, y to its left, z up, feet at z = 0, metres.
#[derive(Clone, Debug)]
pub enum Prim {
    /// A block: centre and half sizes.
    Block {
        c: [f32; 3],
        s: [f32; 3],
        col: Color32,
    },
    /// A limb, pole or rail: a line of a given thickness.
    Limb {
        a: [f32; 3],
        b: [f32; 3],
        w: f32,
        col: Color32,
    },
    /// A wheel standing in the x-z plane.
    Wheel { c: [f32; 3], r: f32, col: Color32 },
}

const SKIN: Color32 = Color32::from_rgb(0xdf, 0xc5, 0xa9);
const DARK: Color32 = Color32::from_rgb(0x33, 0x40, 0x4f);
const HIVIS: Color32 = Color32::from_rgb(0xf2, 0xc9, 0x4c);
const WHITE: Color32 = Color32::from_rgb(0xf3, 0xf5, 0xf8);
const METAL: Color32 = Color32::from_rgb(0x8b, 0x97, 0xa6);
const BED: Color32 = Color32::from_rgb(0xcf, 0xd8, 0xe3);

/// A standing, walking person of height `h` at x offset `x0`: legs and arms swing with the walking phase.
fn person(
    out: &mut Vec<Prim>,
    h: f32,
    x0: f32,
    top: Color32,
    legs: Color32,
    ph: f32,
    amp: f32,
    arms_forward: bool,
) {
    let swing = 0.55 * amp * ph.sin();
    let leg = 0.5 * h;
    // the body drops a little at full stride so the feet stay on the floor
    let hip = 0.5 * h - (1.0 - swing.cos()) * leg;
    let h0 = h;
    let lift = 0.5 * h0 - hip;
    let first = out.len();
    for (side, a) in [(1.0_f32, swing), (-1.0, -swing)] {
        let y = side * 0.085 * h;
        out.push(Prim::Limb {
            a: [x0, y, hip],
            b: [x0 + a.sin() * leg, y, hip - a.cos() * leg],
            w: 0.085 * h,
            col: legs,
        });
    }
    out.push(Prim::Block {
        c: [x0, 0.0, 0.66 * h],
        s: [0.065 * h, 0.115 * h, 0.16 * h],
        col: top,
    });
    for (side, a) in [(1.0_f32, -swing), (-1.0, swing)] {
        let y = side * 0.15 * h;
        let sh = [x0, y, 0.80 * h];
        let hand = if arms_forward {
            [x0 + 0.22 * h, y, 0.58 * h]
        } else {
            [x0 + a.sin() * 0.36 * h, y, 0.80 * h - a.cos() * 0.36 * h]
        };
        out.push(Prim::Limb {
            a: sh,
            b: hand,
            w: 0.055 * h,
            col: top,
        });
    }
    out.push(Prim::Block {
        c: [x0, 0.0, 0.91 * h],
        s: [0.062 * h, 0.062 * h, 0.072 * h],
        col: SKIN,
    });
    // legs were placed from the lowered hip; lower the torso, arms and head with it
    for p in out[first + 2..].iter_mut() {
        match p {
            Prim::Block { c, .. } | Prim::Wheel { c, .. } => c[2] -= lift,
            Prim::Limb { a, b, .. } => {
                a[2] -= lift;
                b[2] -= lift;
            }
        }
    }
}
/// A drip stand beside a person: pole, base and bag.
fn drip_stand(out: &mut Vec<Prim>, x: f32, y: f32) {
    out.push(Prim::Limb {
        a: [x, y, 0.0],
        b: [x, y, 1.9],
        w: 0.03,
        col: METAL,
    });
    out.push(Prim::Limb {
        a: [x - 0.2, y, 0.03],
        b: [x + 0.2, y, 0.03],
        w: 0.04,
        col: METAL,
    });
    out.push(Prim::Limb {
        a: [x, y - 0.2, 0.03],
        b: [x, y + 0.2, 0.03],
        w: 0.04,
        col: METAL,
    });
    out.push(Prim::Block {
        c: [x, y, 1.72],
        s: [0.05, 0.03, 0.1],
        col: WHITE,
    });
}

/// The parts of one figure. `body` colours its top (the run's colour for the person's state), `ph` is the walking
/// phase in radians, `amp` 0 (standing) to 1 (walking).
pub fn build(kind: &str, body: Color32, ph: f32, amp: f32) -> Vec<Prim> {
    let mut out = vec![];
    let h = height(kind);
    match kind {
        "wheelchair" => {
            // rear wheels, castors, seat and back, a seated person with hands on the rims
            for side in [1.0_f32, -1.0] {
                out.push(Prim::Wheel {
                    c: [-0.08, side * 0.31, 0.3],
                    r: 0.3,
                    col: DARK,
                });
                out.push(Prim::Wheel {
                    c: [0.36, side * 0.24, 0.08],
                    r: 0.08,
                    col: DARK,
                });
                out.push(Prim::Limb {
                    a: [-0.2, side * 0.27, 0.5],
                    b: [-0.2, side * 0.27, 0.92],
                    w: 0.03,
                    col: METAL,
                });
                out.push(Prim::Limb {
                    a: [0.05, side * 0.11, 0.52],
                    b: [0.4, side * 0.11, 0.5],
                    w: 0.1,
                    col: DARK,
                });
                out.push(Prim::Limb {
                    a: [0.4, side * 0.11, 0.5],
                    b: [0.42, side * 0.11, 0.14],
                    w: 0.09,
                    col: DARK,
                });
                let reach = 0.1 * amp * ph.sin() * side;
                out.push(Prim::Limb {
                    a: [-0.08, side * 0.2, 1.0],
                    b: [0.0 + reach, side * 0.3, 0.62],
                    w: 0.07,
                    col: body,
                });
            }
            out.push(Prim::Block {
                c: [0.08, 0.0, 0.46],
                s: [0.22, 0.22, 0.03],
                col: METAL,
            });
            out.push(Prim::Block {
                c: [-0.2, 0.0, 0.72],
                s: [0.02, 0.22, 0.2],
                col: METAL,
            });
            out.push(Prim::Block {
                c: [-0.08, 0.0, 0.8],
                s: [0.1, 0.18, 0.27],
                col: body,
            });
            out.push(Prim::Block {
                c: [-0.06, 0.0, 1.2],
                s: [0.1, 0.1, 0.115],
                col: SKIN,
            });
        }
        "patient" => {
            // a hospital bed with a patient, pushed from the head end by a porter; a drip stand on the bed
            for (x, y) in [(-0.85, 0.38), (-0.85, -0.38), (0.85, 0.38), (0.85, -0.38)] {
                out.push(Prim::Wheel {
                    c: [x, y, 0.07],
                    r: 0.07,
                    col: DARK,
                });
                out.push(Prim::Limb {
                    a: [x, y, 0.1],
                    b: [x, y, 0.5],
                    w: 0.04,
                    col: METAL,
                });
            }
            out.push(Prim::Block {
                c: [0.0, 0.0, 0.52],
                s: [1.0, 0.45, 0.04],
                col: METAL,
            });
            out.push(Prim::Block {
                c: [0.0, 0.0, 0.63],
                s: [0.97, 0.42, 0.07],
                col: BED,
            });
            out.push(Prim::Block {
                c: [0.1, 0.0, 0.76],
                s: [0.6, 0.24, 0.07],
                col: body,
            });
            out.push(Prim::Block {
                c: [-0.68, 0.0, 0.8],
                s: [0.1, 0.09, 0.09],
                col: SKIN,
            });
            out.push(Prim::Block {
                c: [-1.0, 0.0, 0.8],
                s: [0.02, 0.45, 0.22],
                col: METAL,
            });
            out.push(Prim::Block {
                c: [1.0, 0.0, 0.72],
                s: [0.02, 0.45, 0.14],
                col: METAL,
            });
            out.push(Prim::Limb {
                a: [-0.9, 0.4, 0.56],
                b: [-0.9, 0.4, 1.95],
                w: 0.03,
                col: METAL,
            });
            out.push(Prim::Block {
                c: [-0.9, 0.4, 1.78],
                s: [0.05, 0.03, 0.1],
                col: WHITE,
            });
            person(&mut out, 1.72, -1.35, WHITE, DARK, ph, amp, true);
        }
        "patientwalk" => {
            person(&mut out, 1.7, 0.0, body, WHITE, ph, amp * 0.7, false);
            drip_stand(&mut out, 0.2, -0.34);
        }
        "aid" => {
            // a walking frame held in front
            person(&mut out, h, 0.0, body, DARK, ph, amp * 0.6, true);
            for side in [1.0_f32, -1.0] {
                let y = side * 0.26;
                out.push(Prim::Limb {
                    a: [0.28, y, 0.0],
                    b: [0.3, y, 0.86],
                    w: 0.03,
                    col: METAL,
                });
                out.push(Prim::Limb {
                    a: [0.58, y, 0.0],
                    b: [0.52, y, 0.86],
                    w: 0.03,
                    col: METAL,
                });
                out.push(Prim::Limb {
                    a: [0.3, y, 0.86],
                    b: [0.52, y, 0.86],
                    w: 0.035,
                    col: METAL,
                });
            }
            out.push(Prim::Limb {
                a: [0.52, -0.26, 0.6],
                b: [0.52, 0.26, 0.6],
                w: 0.03,
                col: METAL,
            });
        }
        "older" => {
            person(&mut out, h, 0.0, body, DARK, ph, amp * 0.7, false);
            out.push(Prim::Limb {
                a: [0.22, -0.28, 0.0],
                b: [0.12, -0.26, 0.86],
                w: 0.03,
                col: DARK,
            });
        }
        "staff" => {
            person(&mut out, h, 0.0, body, DARK, ph, amp, false);
            out.push(Prim::Block {
                c: [0.07 * h, 0.0, 0.7 * h],
                s: [0.004, 0.05, 0.07],
                col: WHITE,
            });
        }
        "maintenance" => {
            person(&mut out, h, 0.0, body, DARK, ph, amp, false);
            // high-visibility band and a hard hat
            out.push(Prim::Block {
                c: [0.0, 0.0, 0.68 * h],
                s: [0.07 * h, 0.12 * h, 0.03 * h],
                col: HIVIS,
            });
            out.push(Prim::Block {
                c: [0.0, 0.0, 0.985 * h],
                s: [0.075 * h, 0.075 * h, 0.022 * h],
                col: HIVIS,
            });
        }
        // adult, youth, child, and an imported model (not read by this app yet) as an adult
        _ => person(&mut out, h, 0.0, body, DARK, ph, amp, false),
    }
    out
}

/// How each person is facing and where they are in their stride, kept between frames (the web app's `state`).
#[derive(Default)]
pub struct Motion {
    h: Vec<f32>,
    ph: Vec<f32>,
    x: Vec<f32>,
    y: Vec<f32>,
    amp: Vec<f32>,
    has: Vec<bool>,
}
impl Motion {
    fn size(&mut self, n: usize) {
        if self.has.len() != n {
            *self = Motion {
                h: vec![0.0; n],
                ph: vec![0.0; n],
                x: vec![0.0; n],
                y: vec![0.0; n],
                amp: vec![0.0; n],
                has: vec![false; n],
            };
        }
    }
    /// Person `i` of `n` is now at (px, py): returns (heading, walking phase, stride 0..1).
    pub fn update(&mut self, n: usize, i: usize, px: f32, py: f32) -> (f32, f32, f32) {
        self.size(n);
        if i >= n {
            return (0.0, 0.9, 0.0);
        }
        const TAU: f32 = std::f32::consts::TAU;
        if !self.has[i] {
            self.has[i] = true;
            self.x[i] = px;
            self.y[i] = py;
            self.h[i] = (i as f32 * 2.399) % TAU;
            return (self.h[i], self.ph[i], self.amp[i]);
        }
        let (dx, dy) = (px - self.x[i], py - self.y[i]);
        let d = dx.hypot(dy);
        if d > 1.5 {
            // a jump (the time slider was moved): keep the heading
            self.x[i] = px;
            self.y[i] = py;
        } else if d > 0.004 {
            let diff = dy.atan2(dx) - self.h[i];
            let diff = diff.sin().atan2(diff.cos());
            self.h[i] += diff * (d / 0.2).min(1.0);
            self.ph[i] += d / 1.4 * TAU;
            self.amp[i] = (self.amp[i] * 0.5 + 0.9).min(1.0);
            self.x[i] = px;
            self.y[i] = py;
        } else {
            self.amp[i] *= 0.9;
        }
        (self.h[i], self.ph[i], self.amp[i])
    }
}

const LIGHT: [f32; 3] = [0.39, -0.29, 0.83];
fn shade(c: Color32, n: [f32; 3]) -> Color32 {
    let d = (n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2]).max(0.0);
    let f = 0.62 + 0.38 * d;
    Color32::from_rgb(
        (c.r() as f32 * f) as u8,
        (c.g() as f32 * f) as u8,
        (c.b() as f32 * f) as u8,
    )
}

/// What the 3D view draws: a flat face (3 or more points) or a line of a given width in metres.
pub enum Piece {
    Face(Vec<(f64, f64, f32)>, Color32),
    Line([(f64, f64, f32); 2], f32, Color32),
}

/// A figure's parts in the model: at `pos` (feet), turned to heading `psi`.
pub fn place(prims: &[Prim], pos: (f64, f64, f32), psi: f32) -> Vec<Piece> {
    let (c, s) = (psi.cos(), psi.sin());
    let w = |p: [f32; 3]| -> (f64, f64, f32) {
        (
            pos.0 + (p[0] * c - p[1] * s) as f64,
            pos.1 + (p[0] * s + p[1] * c) as f64,
            pos.2 + p[2],
        )
    };
    let rot = |n: [f32; 3]| [n[0] * c - n[1] * s, n[0] * s + n[1] * c, n[2]];
    let mut out = vec![];
    for p in prims {
        match p {
            Prim::Block { c: ct, s: hs, col } => {
                let k = |sx: f32, sy: f32, sz: f32| {
                    w([ct[0] + sx * hs[0], ct[1] + sy * hs[1], ct[2] + sz * hs[2]])
                };
                let faces: [([f32; 3], [(f64, f64, f32); 4]); 6] = [
                    (
                        [0.0, 0.0, 1.0],
                        [
                            k(-1.0, -1.0, 1.0),
                            k(1.0, -1.0, 1.0),
                            k(1.0, 1.0, 1.0),
                            k(-1.0, 1.0, 1.0),
                        ],
                    ),
                    (
                        [0.0, 0.0, -1.0],
                        [
                            k(-1.0, -1.0, -1.0),
                            k(1.0, -1.0, -1.0),
                            k(1.0, 1.0, -1.0),
                            k(-1.0, 1.0, -1.0),
                        ],
                    ),
                    (
                        [1.0, 0.0, 0.0],
                        [
                            k(1.0, -1.0, -1.0),
                            k(1.0, 1.0, -1.0),
                            k(1.0, 1.0, 1.0),
                            k(1.0, -1.0, 1.0),
                        ],
                    ),
                    (
                        [-1.0, 0.0, 0.0],
                        [
                            k(-1.0, -1.0, -1.0),
                            k(-1.0, 1.0, -1.0),
                            k(-1.0, 1.0, 1.0),
                            k(-1.0, -1.0, 1.0),
                        ],
                    ),
                    (
                        [0.0, 1.0, 0.0],
                        [
                            k(-1.0, 1.0, -1.0),
                            k(1.0, 1.0, -1.0),
                            k(1.0, 1.0, 1.0),
                            k(-1.0, 1.0, 1.0),
                        ],
                    ),
                    (
                        [0.0, -1.0, 0.0],
                        [
                            k(-1.0, -1.0, -1.0),
                            k(1.0, -1.0, -1.0),
                            k(1.0, -1.0, 1.0),
                            k(-1.0, -1.0, 1.0),
                        ],
                    ),
                ];
                for (n, q) in faces {
                    out.push(Piece::Face(q.to_vec(), shade(*col, rot(n))));
                }
            }
            Prim::Limb { a, b, w: wd, col } => out.push(Piece::Line([w(*a), w(*b)], *wd, *col)),
            Prim::Wheel { c: ct, r, col } => {
                let ring: Vec<(f64, f64, f32)> = (0..10)
                    .map(|i| {
                        let a = i as f32 / 10.0 * std::f32::consts::TAU;
                        w([ct[0] + r * a.cos(), ct[1], ct[2] + r * a.sin()])
                    })
                    .collect();
                out.push(Piece::Face(
                    ring,
                    shade(*col, rot([0.0, 1.0, 0.0]).map(f32::abs)),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile(name: &str, figure: Option<&str>) -> Profile {
        let mut p = Profile {
            id: "p".into(),
            name: name.into(),
            speed: 1.0,
            extra: Default::default(),
        };
        if let Some(f) = figure {
            p.extra.insert("figure".into(), serde_json::json!(f));
        }
        p
    }
    /// The kind picked for a profile is the web app's, for its own presets and a list of names.
    #[test]
    fn kind_of_matches_the_web_app() {
        let w = web();
        let mut n = 0;
        for list in ["cases", "presets"] {
            for c in w[list].as_array().unwrap() {
                let p = profile(c[0].as_str().unwrap(), c[1].as_str());
                assert_eq!(kind_of(&p), c[2].as_str().unwrap(), "{list}: {c}");
                n += 1;
            }
        }
        assert!(n >= 50);
        assert_eq!(kinds().len(), 11);
        assert_eq!(height("child"), 1.2);
    }
    /// Every kind builds, stands on the floor, is no taller than its height and no wider than a bed.
    #[test]
    fn every_kind_builds_within_its_size() {
        for (k, _) in kinds() {
            for (ph, amp) in [(0.0, 0.0), (1.3, 1.0), (4.0, 1.0)] {
                let prims = build(&k, Color32::RED, ph, amp);
                assert!(prims.len() >= 6, "{k}");
                let pieces = place(&prims, (10.0, 20.0, 3.0), 0.7);
                let (mut lo, mut hi, mut far) = (f32::MAX, f32::MIN, 0.0_f64);
                let mut see = |q: &(f64, f64, f32)| {
                    lo = lo.min(q.2);
                    hi = hi.max(q.2);
                    far = far.max((q.0 - 10.0).hypot(q.1 - 20.0));
                };
                for p in &pieces {
                    match p {
                        Piece::Face(q, _) => q.iter().for_each(&mut see),
                        Piece::Line(q, _, _) => q.iter().for_each(&mut see),
                    }
                }
                assert!(lo >= 3.0 - 0.02 && lo <= 3.0 + 0.12, "{k}: feet at {lo}");
                assert!(
                    hi <= 3.0 + height(&k) + 0.03,
                    "{k}: top {hi} over {}",
                    height(&k)
                );
                // the longest is a bed with the porter behind it
                assert!(far < 1.9, "{k}: reaches {far} m");
            }
        }
    }
    /// Walking turns a figure to face the way it goes and advances its stride; standing lets the stride die away.
    #[test]
    fn motion_faces_travel() {
        let mut m = Motion::default();
        m.update(3, 1, 0.0, 0.0);
        let mut last = (0.0, 0.0, 0.0);
        for k in 1..40 {
            last = m.update(3, 1, 0.0, k as f32 * 0.06);
        }
        assert!(
            (last.0 - std::f32::consts::FRAC_PI_2).abs() < 0.01,
            "faces +y: {}",
            last.0
        );
        assert!(last.1 > 9.0 && last.2 > 0.9);
        for _ in 0..40 {
            last = m.update(3, 1, 0.0, 39.0 * 0.06);
        }
        assert!(last.2 < 0.05);
        // a jump keeps the heading; a different head count starts again
        let h = m.update(3, 1, 50.0, 50.0).0;
        assert!((h - std::f32::consts::FRAC_PI_2).abs() < 0.01);
        assert_eq!(m.update(4, 1, 0.0, 0.0).1, 0.0);
    }
    /// Drawing figures does not change a run: the sample building with the 3D view drawn every few steps (figures
    /// on, then dots) ends at the same time, average and longest walk as the engine alone (web 172.7 s).
    #[test]
    fn figures_do_not_change_the_run() {
        use crate::app::{App, View, SAMPLE};
        let model = es_core::Model::from_json(SAMPLE).unwrap();
        let mut plain = model.clone();
        plain.params.mode = "sfpe".into();
        let alone = es_engines::agents::run(&plain, 2000.0).unwrap().summary();
        let ctx = egui::Context::default();
        let mut app = App::with_model(model, "Sample");
        app.view = View::View3d;
        app.cam3.k = 40.0; // close enough for figures
        app.engine = 1;
        app.run(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 880.0),
            )),
            ..Default::default()
        };
        let mut frames = 0;
        loop {
            let rs = app.agents.as_mut().unwrap();
            if !rs.running {
                break;
            }
            rs.tick(0.016);
            app.cam3.figures = frames % 3 != 2;
            let _ = ctx.run(input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| crate::view3d::ui(&mut app, ui));
            });
            frames += 1;
        }
        assert!(frames >= 3, "{frames} frames drawn during the run");
        // playback with figures, the slider moved about
        for t in [10.0, 60.0, 61.0, 150.0, 5.0] {
            app.agents.as_mut().unwrap().play_t = t;
            app.cam3.figures = true;
            let _ = ctx.run(input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| crate::view3d::ui(&mut app, ui));
            });
        }
        let s = app.agents.as_ref().unwrap().sim.summary();
        assert_eq!((s.total, s.out), (alone.total, alone.out));
        assert_eq!(
            (s.time, s.avg_time, s.max_travel),
            (alone.time, alone.avg_time, alone.max_travel)
        );
        assert!((s.time - 172.7).abs() < 0.05);
    }
}
