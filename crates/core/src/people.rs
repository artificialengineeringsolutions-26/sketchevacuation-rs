//! People placed one by one on the plan (the project's `people` list: id, floor, x, y, profile).
//! The same rules as the web app's People tool, so a click gives the same block of people in both.
use crate::geom::point_in_poly;
use crate::model::Model;
use serde_json::{json, Value};

/// Index of the smallest room on a floor that holds a point (as the web app's roomAtPoint).
pub fn room_at(m: &Model, floor: &str, x: f64, y: f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, r) in m.rooms.iter().enumerate() {
        if r.floor == floor && point_in_poly(x, y, &r.pts) {
            let a = crate::geom::area(&r.pts).abs();
            if best.is_none_or(|b| a < b.1) {
                best = Some((i, a));
            }
        }
    }
    best.map(|b| b.0)
}
/// The placed people as (floor, x, y, profile).
pub fn list(m: &Model) -> Vec<(String, f64, f64, String)> {
    let s = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let f = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    m.extra
        .get("people")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|p| (s(p, "floor"), f(p, "x"), f(p, "y"), s(p, "profile")))
                .collect()
        })
        .unwrap_or_default()
}
/// How many placed people stand in a room, and how many stand in no room at all.
pub fn counts(m: &Model) -> (Vec<usize>, usize) {
    let mut per = vec![0; m.rooms.len()];
    let mut lost = 0;
    for (fl, x, y, _) in list(m) {
        match room_at(m, &fl, x, y) {
            Some(i) => per[i] += 1,
            None => lost += 1,
        }
    }
    (per, lost)
}
/// Math.hypot as the web app's JavaScript engine (V8) works it out: scaled, with a compensated sum. Points at the
/// same nominal distance are ordered by the last bits of this value, so it has to be the same sum.
fn hyp(x: f64, y: f64) -> f64 {
    let max = x.abs().max(y.abs());
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut comp) = (0.0, 0.0);
    for v in [x, y] {
        let n = v.abs() / max;
        let summand = n * n - comp;
        let prel = sum + summand;
        comp = (prel - sum) - summand;
        sum = prel;
    }
    sum.sqrt() * max
}
fn fix3(x: f64) -> f64 {
    format!("{x:.3}").parse().unwrap_or(x)
}
/// Place `n` people around a point, in a compact block at spacing `gap`, inside the room clicked: square rings
/// around the click, nearest first, skipping obstructions, other rooms and spots too close (0.8 × the spacing)
/// to someone already there. Returns how many were placed and the room's name.
pub fn place(
    m: &mut Model,
    floor: &str,
    w: [f64; 2],
    n: usize,
    gap: f64,
    profile: &str,
) -> Result<(usize, String), String> {
    let Some(ri) = room_at(m, floor, w[0], w[1]) else {
        return Err("Click inside a room to place people.".into());
    };
    let n = n.clamp(1, 2000);
    let gap = gap.clamp(0.4, 5.0);
    let prof = if m.profiles.iter().any(|q| q.id == profile) {
        profile.to_string()
    } else {
        m.profiles.first().map(|q| q.id.clone()).unwrap_or_default()
    };
    let there: Vec<[f64; 2]> = list(m)
        .into_iter()
        .filter(|p| p.0 == floor)
        .map(|p| [p.1, p.2])
        .collect();
    let blocked = |x: f64, y: f64| {
        m.obstacles
            .iter()
            .any(|o| o.floor == floor && point_in_poly(x, y, &o.pts))
            || room_at(m, floor, x, y) != Some(ri)
            || there.iter().any(|q| hyp(q[0] - x, q[1] - y) < gap * 0.8)
    };
    let mut out: Vec<[f64; 2]> = vec![];
    let mut ring: i64 = 0;
    while out.len() < n && ring < 200 {
        let mut cand = vec![];
        for i in -ring..=ring {
            for j in -ring..=ring {
                if i.abs().max(j.abs()) == ring {
                    cand.push([w[0] + i as f64 * gap, w[1] + j as f64 * gap]);
                }
            }
        }
        // a stable sort, as in the web app, so equal distances keep their order
        cand.sort_by(|a, b| {
            hyp(a[0] - w[0], a[1] - w[1])
                .partial_cmp(&hyp(b[0] - w[0], b[1] - w[1]))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for c in cand {
            if out.len() >= n {
                break;
            }
            if !blocked(c[0], c[1])
                && !out
                    .iter()
                    .any(|q| hyp(q[0] - c[0], q[1] - c[1]) < gap * 0.8)
            {
                out.push(c);
            }
        }
        ring += 1;
    }
    if out.is_empty() {
        return Err("No free space there. Try another spot or a smaller spacing.".into());
    }
    let name = m.rooms[ri].name.clone();
    let e = m.extra.entry("people").or_insert_with(|| json!([]));
    if !e.is_array() {
        *e = json!([]);
    }
    let a = e.as_array_mut().unwrap();
    let mut k = a.len();
    for c in &out {
        k += 1;
        while a.iter().any(|p| p["id"] == format!("p{k}")) {
            k += 1;
        }
        a.push(json!({ "id": format!("p{k}"), "floor": floor, "x": fix3(c[0]), "y": fix3(c[1]), "profile": prof }));
    }
    Ok((out.len(), name))
}
