//! High-rise quick setup (same rules as the web app's highrise.js): stack a typical floor N storeys high
//! and add switchback stair cores. A core is two flights side by side per storey; the floor landing
//! alternates between the two ends, so each landing edge carries one flight arriving and one leaving,
//! each on its own half. 0.3 m is kept clear beside the flights so nobody arrives against a wall.
use crate::model::{Floor, Link, Model, Opening, Pt, Room};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cores {
    Single,
    Twin,
    Scissor,
    None,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub storeys: usize,
    /// Floor to floor, m.
    pub h: f64,
    pub plate_l: f64,
    pub plate_w: f64,
    pub usage: String,
    pub factor: f64,
    pub cores: Cores,
    pub stair_w: f64,
    pub door_w: f64,
    pub exit_w: f64,
    pub riser: f64,
    pub tread: f64,
    pub main_exit: bool,
    pub main_exit_w: f64,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            storeys: 12,
            h: 3.5,
            plate_l: 40.0,
            plate_w: 20.0,
            usage: "Office".into(),
            factor: 10.0,
            cores: Cores::Twin,
            stair_w: 1.2,
            door_w: 0.9,
            exit_w: 1.0,
            riser: 0.175,
            tread: 0.25,
            main_exit: true,
            main_exit_w: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CoreSize {
    pub w: f64,
    pub gap: f64,
    pub m: f64,
    pub risers: usize,
    pub riser: f64,
    pub tread: f64,
    pub run: f64,
    pub land: f64,
    pub depth: f64,
    pub length: f64,
}

fn r4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

pub fn core_size(o: &Options) -> CoreSize {
    let w = o.stair_w.max(0.6);
    let gap = 0.2;
    let nr = ((o.h / o.riser.max(0.1)).round() as usize).max(2);
    let run = r4((nr - 1) as f64 * o.tread);
    let land = w.max(1.0);
    let m = 0.3;
    CoreSize {
        w,
        gap,
        m,
        risers: nr,
        riser: r4(o.h / nr as f64),
        tread: o.tread,
        run,
        land,
        depth: r4(2.0 * w + gap + 2.0 * m),
        length: r4(2.0 * land + run),
    }
}

pub struct Built {
    pub model: Model,
    pub warnings: Vec<String>,
    pub core: CoreSize,
}

/// A core over `floors` (lowest first): origin `o` at the outer corner of end A, `u` along the core,
/// `v` across it toward the floor plate.
#[allow(clippy::too_many_arguments)]
pub fn core(
    o: &Options,
    k: &CoreSize,
    origin: Pt,
    u: Pt,
    v: Pt,
    floors: &[Floor],
    tag: &str,
    id: &mut dyn FnMut() -> String,
    out: &mut Model,
) {
    let at = |a: f64, b: f64| -> Pt {
        [
            r4(origin[0] + u[0] * a + v[0] * b),
            r4(origin[1] + u[1] * a + v[1] * b),
        ]
    };
    let l1 = k.m + k.w / 2.0;
    let l2 = k.m + k.w + k.gap + k.w / 2.0;
    let (ae, be) = (k.land, k.land + k.run);
    let dw = o.door_w.min(k.land - 0.1);
    let ew = o.exit_w.min(k.land - 0.1);
    for (i, f) in floors.iter().enumerate() {
        let at_a = i % 2 == 0;
        let (u0, u1) = if at_a { (0.0, ae) } else { (be, k.length) };
        out.rooms.push(Room {
            id: id(),
            floor: f.id.clone(),
            name: format!("{tag} landing"),
            pts: vec![at(u0, 0.0), at(u1, 0.0), at(u1, k.depth), at(u0, k.depth)],
            usage: "Circulation only (no occupants)".into(),
            factor: 0.0,
            ..Default::default()
        });
        let um = (u0 + u1) / 2.0;
        out.doors.push(Opening {
            id: id(),
            floor: f.id.clone(),
            name: String::new(),
            a: at(um - dw / 2.0, k.depth),
            b: at(um + dw / 2.0, k.depth),
            extra: door_extra(),
        });
        if i == 0 {
            out.exits.push(Opening {
                id: id(),
                floor: f.id.clone(),
                name: format!("{tag} final exit"),
                a: at(um - ew / 2.0, 0.0),
                b: at(um + ew / 2.0, 0.0),
                extra: Map::new(),
            });
        }
        if i + 1 < floors.len() {
            let (a, b) = if at_a {
                (at(ae, l1), at(be, l1))
            } else {
                (at(be, l2), at(ae, l2))
            };
            out.links.push(Link {
                id: id(),
                kind: "stair".into(),
                name: format!("{tag} {} to {}", f.name, floors[i + 1].name),
                floor_a: f.id.clone(),
                floor_b: floors[i + 1].id.clone(),
                a,
                b,
                width: k.w,
                riser: k.riser,
                tread: k.tread,
                oneway: 0,
                speed_mod: 1.0,
                extra: Map::new(),
            });
        }
    }
}
fn door_extra() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("flow".into(), 0.into());
    m.insert("oneway".into(), 0.into());
    m.insert("wait".into(), 0.into());
    m
}

/// The whole building on a plain floor plate (length × width), keeping `base`'s profiles and settings.
pub fn build(o: &Options, base: &Model) -> Built {
    let mut n = 0usize;
    let mut id = move || {
        n += 1;
        format!("h{n}")
    };
    let mut m = Model {
        name: format!("{}-storey building", o.storeys),
        profiles: base.profiles.clone(),
        params: base.params.clone(),
        extra: base.extra.clone(),
        ..Default::default()
    };
    m.extra.remove("views");
    let storeys = o.storeys.clamp(1, 200);
    let h = o.h.max(2.4);
    for i in 0..storeys {
        m.floors.push(Floor {
            id: id(),
            name: if i == 0 {
                "Ground".into()
            } else {
                format!("Level {i}")
            },
            z: r4(i as f64 * h),
            h: r4((h - 0.3).min(3.0)),
            extra: Map::new(),
        });
    }
    let (l, w) = (o.plate_l.max(4.0), o.plate_w.max(4.0));
    let profile = base
        .profiles
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "p1".into());
    let floors = m.floors.clone();
    for f in &floors {
        let mut extra = Map::new();
        extra.insert("profile".into(), Value::String(profile.clone()));
        extra.insert("speedMod".into(), 1.into());
        m.rooms.push(Room {
            id: id(),
            floor: f.id.clone(),
            name: "Floor plate".into(),
            pts: vec![[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]],
            usage: o.usage.clone(),
            factor: o.factor,
            extra,
            ..Default::default()
        });
    }
    if o.main_exit {
        let ew = o.main_exit_w.max(0.5);
        m.exits.push(Opening {
            id: id(),
            floor: floors[0].id.clone(),
            name: "Main entrance".into(),
            a: [l / 2.0 - ew / 2.0, w],
            b: [l / 2.0 + ew / 2.0, w],
            extra: Map::new(),
        });
    }
    let mut o2 = o.clone();
    o2.h = h;
    let k = core_size(&o2);
    let mut warnings = vec![];
    let xs: Vec<f64> = match o.cores {
        Cores::Single => vec![0.0],
        Cores::Twin => vec![0.0, l - k.length],
        Cores::Scissor => vec![l / 2.0 - k.length - 0.15, l / 2.0 + 0.15],
        Cores::None => vec![],
    };
    if o.cores == Cores::Twin && 2.0 * k.length > l {
        warnings.push(format!(
            "The plate is {l:.1} m long; two cores need {:.1} m.",
            2.0 * k.length
        ));
    }
    let names = match o.cores {
        Cores::Scissor => ["Scissor stair A", "Scissor stair B"],
        _ => ["Stair 1", "Stair 2"],
    };
    for (s, x) in xs.iter().enumerate() {
        core(
            &o2,
            &k,
            [*x, -k.depth],
            [1.0, 0.0],
            [0.0, 1.0],
            &floors,
            names[s],
            &mut id,
            &mut m,
        );
    }
    Built {
        model: m,
        warnings,
        core: k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn twin_cores_twenty_storeys() {
        let o = Options {
            storeys: 20,
            ..Default::default()
        };
        let b = build(&o, &Model::default());
        assert_eq!(b.model.floors.len(), 20);
        assert_eq!(b.model.links.len(), 38);
        assert_eq!(b.model.exits.len(), 3);
        assert_eq!(b.core.risers, 20);
        assert!(b.warnings.is_empty());
    }
}
