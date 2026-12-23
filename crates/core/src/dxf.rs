//! DXF reader (ASCII DXF, R12 to 2018): lines, polylines, circles, arcs and block inserts, turned into simple
//! paths in metres. A port of the web app's dxf.js; the two give the same paths on the same file.
//! DWG files are binary and proprietary: save them as DXF in the CAD program.
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub layer: String,
    pub closed: bool,
    pub pts: Vec<[f64; 2]>,
    pub block: String,
}
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    /// metres per drawing unit, when the file says
    pub unit: Option<f64>,
    /// paths in metres (or drawing units when `unit` is None), y down like the plan
    pub paths: Vec<Path>,
    /// layer name and number of paths, in order of first use
    pub layers: Vec<(String, usize)>,
    pub bbox: [f64; 4],
}

pub fn unit_name(k: f64) -> &'static str {
    match k {
        k if (k - 0.0254).abs() < 1e-9 => "inches",
        k if (k - 0.3048).abs() < 1e-9 => "feet",
        k if (k - 0.001).abs() < 1e-9 => "millimetres",
        k if (k - 0.01).abs() < 1e-9 => "centimetres",
        k if (k - 0.1).abs() < 1e-9 => "decimetres",
        _ => "metres",
    }
}
fn unit_of(n: i64) -> Option<f64> {
    match n {
        1 => Some(0.0254),
        2 => Some(0.3048),
        4 => Some(0.001),
        5 => Some(0.01),
        6 => Some(1.0),
        14 => Some(0.1),
        _ => None,
    }
}

#[derive(Clone, Default)]
struct Ent {
    typ: String,
    layer: String,
    g: HashMap<i64, String>,
    verts: Vec<Ent>,
    lw: Vec<[f64; 3]>,
}
impl Ent {
    fn n(&self, c: i64) -> f64 {
        self.g
            .get(&c)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(f64::NAN)
    }
    fn n0(&self, c: i64) -> f64 {
        let v = self.n(c);
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }
}
fn num(v: &str) -> f64 {
    v.trim().parse().unwrap_or(f64::NAN)
}
fn pairs(text: &str) -> Vec<(i64, String)> {
    let l: Vec<&str> = text.split('\n').map(|s| s.trim_end_matches('\r')).collect();
    let mut out = Vec::with_capacity(l.len() / 2);
    let mut i = 0;
    while i + 1 < l.len() {
        out.push((
            l[i].trim()
                .parse::<f64>()
                .map(|v| v as i64)
                .unwrap_or(i64::MIN),
            l[i + 1].trim().to_string(),
        ));
        i += 2;
    }
    out
}
fn read_entities(p: &[(i64, String)], mut i: usize, stop: &str) -> (Vec<Ent>, usize) {
    let mut ents: Vec<Ent> = vec![];
    let mut cur: Option<Ent> = None;
    let mut poly: Option<usize> = None;
    fn flush(cur: &mut Option<Ent>, poly: Option<usize>, ents: &mut Vec<Ent>) -> Option<usize> {
        let mut made = None;
        if let Some(c) = cur.take() {
            if c.typ == "VERTEX" {
                if let Some(k) = poly {
                    ents[k].verts.push(c);
                }
            } else if c.typ != "SEQEND" {
                ents.push(c);
                made = Some(ents.len() - 1);
            }
        }
        made
    }
    while i < p.len() {
        let (c, v) = (&p[i].0, &p[i].1);
        if *c == 0 {
            if let Some(k) = flush(&mut cur, poly, &mut ents) {
                if ents[k].typ == "POLYLINE" {
                    poly = Some(k);
                }
            }
            if v == stop {
                return (ents, i);
            }
            if v == "SEQEND" {
                poly = None;
                i += 1;
                continue;
            }
            cur = Some(Ent {
                typ: v.clone(),
                layer: "0".into(),
                ..Default::default()
            });
            i += 1;
            continue;
        }
        if let Some(e) = cur.as_mut() {
            if *c == 8 {
                e.layer = v.clone();
            } else if e.typ == "LWPOLYLINE" && (*c == 10 || *c == 20 || *c == 42) {
                if *c == 10 {
                    e.lw.push([num(v), 0.0, 0.0]);
                } else if let Some(last) = e.lw.last_mut() {
                    last[if *c == 20 { 1 } else { 2 }] = num(v);
                }
            } else {
                e.g.entry(*c).or_insert_with(|| v.clone());
            }
        }
        i += 1;
    }
    flush(&mut cur, poly, &mut ents);
    (ents, i)
}
fn bulge_pts(p: [f64; 2], q: [f64; 2], b: f64) -> Vec<[f64; 2]> {
    if !(b.abs() >= 1e-9) {
        return vec![];
    }
    let th = 4.0 * b.atan();
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let c = dx.hypot(dy);
    if c < 1e-9 {
        return vec![];
    }
    let r = c / (2.0 * (th / 2.0).sin());
    let (mx, my) = ((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0);
    let h = r * (th / 2.0).cos();
    let (nx, ny) = (-dy / c, dx / c);
    let (cx, cy) = (mx + nx * h, my + ny * h);
    let a0 = (p[1] - cy).atan2(p[0] - cx);
    let n = ((th.abs() / 0.2).ceil() as i64).clamp(2, 32);
    (1..n)
        .map(|k| {
            let a = a0 + th * k as f64 / n as f64;
            [cx + r.abs() * a.cos(), cy + r.abs() * a.sin()]
        })
        .collect()
}
fn arc_pts(cx: f64, cy: f64, r: f64, a0: f64, a1: f64) -> Vec<[f64; 2]> {
    let mut sweep = a1 - a0;
    if sweep <= 0.0 {
        sweep += std::f64::consts::PI * 2.0;
    }
    let n = ((sweep / 0.12).ceil() as i64).clamp(6, 72);
    (0..=n)
        .map(|k| {
            let a = a0 + sweep * k as f64 / n as f64;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}
#[derive(Clone, Copy)]
struct Xf {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
    r: f64,
}
struct Raw {
    layer: String,
    pts: Vec<[f64; 2]>,
    closed: bool,
    block: String,
}
#[allow(clippy::too_many_arguments)]
fn to_paths(
    ents: &[Ent],
    blocks: &HashMap<String, (Vec<Ent>, [f64; 2])>,
    xf: Xf,
    depth: usize,
    out: &mut Vec<Raw>,
    layer_override: Option<&str>,
    blk: &str,
) {
    let t = |p: [f64; 2]| {
        let (x, y) = (p[0] * xf.sx, p[1] * xf.sy);
        let (c, s) = (xf.r.cos(), xf.r.sin());
        [xf.x + x * c - y * s, xf.y + x * s + y * c]
    };
    for e in ents {
        if out.len() > 120000 {
            return;
        }
        let layer = match layer_override {
            Some(l) if e.layer == "0" => l.to_string(),
            _ => e.layer.clone(),
        };
        let mut add = |pts: Vec<[f64; 2]>, closed: bool| {
            if pts.len() >= 2 {
                out.push(Raw {
                    layer: layer.clone(),
                    pts: pts.into_iter().map(t).collect(),
                    closed,
                    block: blk.to_string(),
                });
            }
        };
        let closed_flag = (e.n0(70) as i64 & 1) == 1;
        let poly = |v: &[[f64; 3]], closed: bool| {
            let mut pts = vec![];
            for (k, p) in v.iter().enumerate() {
                pts.push([p[0], p[1]]);
                let q = v.get(k + 1).or(if closed { v.first() } else { None });
                if let Some(q) = q {
                    pts.extend(bulge_pts([p[0], p[1]], [q[0], q[1]], p[2]));
                }
            }
            pts
        };
        match e.typ.as_str() {
            "LINE" => add(vec![[e.n(10), e.n(20)], [e.n(11), e.n(21)]], false),
            "LWPOLYLINE" => add(poly(&e.lw, closed_flag), closed_flag),
            "POLYLINE" => {
                let v: Vec<[f64; 3]> = e
                    .verts
                    .iter()
                    .map(|v| [v.n(10), v.n(20), v.n0(42)])
                    .collect();
                add(poly(&v, closed_flag), closed_flag)
            }
            "CIRCLE" => {
                let mut p = arc_pts(e.n(10), e.n(20), e.n(40), 0.0, std::f64::consts::PI * 2.0);
                p.pop();
                add(p, true)
            }
            "ARC" => add(
                arc_pts(
                    e.n(10),
                    e.n(20),
                    e.n(40),
                    e.n0(50).to_radians(),
                    e.n0(51).to_radians(),
                ),
                false,
            ),
            "INSERT" if depth < 6 => {
                let Some(name) = e.g.get(&2) else { continue };
                let Some(b) = blocks.get(name) else { continue };
                let sx = if e.g.contains_key(&41) { e.n(41) } else { 1.0 };
                let sy = if e.g.contains_key(&42) { e.n(42) } else { 1.0 };
                let r = e.n0(50).to_radians();
                let ip = t([e.n0(10), e.n0(20)]);
                let mut nxf = Xf {
                    x: ip[0],
                    y: ip[1],
                    sx: xf.sx * sx,
                    sy: xf.sy * sy,
                    r: xf.r + r,
                };
                let (bx, by) = (b.1[0] * nxf.sx, b.1[1] * nxf.sy);
                let (c, s) = (nxf.r.cos(), nxf.r.sin());
                nxf.x -= bx * c - by * s;
                nxf.y -= bx * s + by * c;
                to_paths(&b.0, blocks, nxf, depth + 1, out, Some(&e.layer), name);
            }
            _ => {}
        }
    }
}

/// Parse a DXF file.
pub fn parse(text: &str) -> Drawing {
    let p = pairs(text);
    let mut unit = None;
    let mut blocks: HashMap<String, (Vec<Ent>, [f64; 2])> = HashMap::new();
    let mut ents: Vec<Ent> = vec![];
    let mut i = 0;
    while i < p.len() {
        let (c, v) = (p[i].0, p[i].1.as_str());
        if c == 9 && v == "$INSUNITS" {
            unit = p
                .get(i + 1)
                .and_then(|q| q.1.trim().parse::<f64>().ok())
                .and_then(|n| unit_of(n as i64));
        }
        if c == 0 && v == "BLOCK" {
            let (mut name, mut base, mut j) = (String::new(), [0.0, 0.0], i + 1);
            while j < p.len() && p[j].0 != 0 {
                match p[j].0 {
                    2 => name = p[j].1.clone(),
                    10 => base[0] = num(&p[j].1),
                    20 => base[1] = num(&p[j].1),
                    _ => {}
                }
                j += 1;
            }
            let (e, k) = read_entities(&p, j, "ENDBLK");
            blocks.insert(name, (e, base));
            i = k;
        }
        if c == 2 && v == "ENTITIES" && i > 0 && p[i - 1].1 == "SECTION" {
            let (e, k) = read_entities(&p, i + 1, "ENDSEC");
            ents.extend(e);
            i = k;
        }
        i += 1;
    }
    let mut raw = vec![];
    to_paths(
        &ents,
        &blocks,
        Xf {
            x: 0.0,
            y: 0.0,
            sx: 1.0,
            sy: 1.0,
            r: 0.0,
        },
        0,
        &mut raw,
        None,
        "",
    );
    let k = unit.unwrap_or(1.0);
    let mut d = Drawing {
        unit,
        bbox: [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        ..Default::default()
    };
    for r in raw {
        if !r.pts.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
            continue;
        }
        let mut pts: Vec<[f64; 2]> = r.pts.iter().map(|q| [q[0] * k, -q[1] * k]).collect();
        let mut closed = r.closed;
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        if pts.len() > 3 && (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6 {
            pts.pop();
            closed = true;
        }
        match d.layers.iter_mut().find(|l| l.0 == r.layer) {
            Some(l) => l.1 += 1,
            None => d.layers.push((r.layer.clone(), 1)),
        }
        for q in &pts {
            d.bbox[0] = d.bbox[0].min(q[0]);
            d.bbox[1] = d.bbox[1].min(q[1]);
            d.bbox[2] = d.bbox[2].max(q[0]);
            d.bbox[3] = d.bbox[3].max(q[1]);
        }
        d.paths.push(Path {
            layer: r.layer,
            closed,
            pts,
            block: r.block,
        });
    }
    d
}
/// Guess the unit when the file does not say: a building floor is tens of metres across.
pub fn guess_unit(bb: [f64; 4]) -> f64 {
    let span = (bb[2] - bb[0]).max(bb[3] - bb[1]);
    if !span.is_finite() || span <= 0.0 {
        1.0
    } else if span > 2000.0 {
        0.001
    } else if span > 400.0 {
        0.01
    } else {
        1.0
    }
}
/// Signed area of a closed path.
pub fn area(pts: &[[f64; 2]]) -> f64 {
    let mut a = 0.0;
    for i in 0..pts.len() {
        let (p, q) = (pts[i], pts[(i + 1) % pts.length_hint()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a / 2.0
}
trait LenHint {
    fn length_hint(&self) -> usize;
}
impl LenHint for [[f64; 2]] {
    fn length_hint(&self) -> usize {
        self.len()
    }
}
