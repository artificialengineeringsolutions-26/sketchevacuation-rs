//! Occupant load of a room: seating count, a fixed number, or area ÷ m² per person
//! (rounded up, as the web app's `roomLoad`).
use crate::{geom, model::Room};
use serde_json::Value;

pub fn room_load(r: &Room) -> u32 {
    let area = geom::area(&r.pts);
    if let Some(s) = &r.seating {
        if !s.kind.is_empty() {
            return seating_present(&s.kind, &s.v, area);
        }
    }
    if let Some(o) = r.over_ride {
        if o.is_finite() {
            return o.max(0.0).round() as u32;
        }
    }
    if r.factor > 0.0 {
        (area / r.factor - 1e-9).ceil().max(0.0) as u32
    } else {
        0
    }
}

fn num(v: &serde_json::Map<String, Value>, k: &str) -> f64 {
    v.get(k)
        .and_then(|x| {
            x.as_f64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        })
        .filter(|x| x.is_finite() && *x > 0.0)
        .unwrap_or(0.0)
}
fn frac(v: &serde_json::Map<String, Value>, k: &str) -> f64 {
    match v.get(k).and_then(|x| x.as_f64()) {
        Some(x) if x.is_finite() => x.clamp(0.0, 1.0),
        _ => 1.0,
    }
}

/// People present for stadium seating (same arithmetic as the web app's `seatingLoad`).
pub fn seating_present(kind: &str, v: &serde_json::Map<String, Value>, area: f64) -> u32 {
    let seated = kind != "standing";
    let gross: f64 = match kind {
        "seats" => num(v, "seats").round(),
        "rows" => num(v, "rows").round() * num(v, "perRow").round(),
        "bench" => {
            if num(v, "benchW") > 0.0 {
                num(v, "rows").round().max(1.0)
                    * (num(v, "benchLen") / num(v, "benchW") - 1e-9).ceil()
            } else {
                0.0
            }
        }
        "standing" => {
            let a = if num(v, "standArea") > 0.0 {
                num(v, "standArea")
            } else {
                area
            };
            let f = num(v, "standFactor");
            if f <= 0.0 {
                0.0
            } else if v
                .get("roundDown")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
            {
                (a / f + 1e-9).floor()
            } else {
                (a / f - 1e-9).ceil()
            }
        }
        _ => 0.0,
    };
    let unusable = if seated {
        gross.min(num(v, "unusable").round())
    } else {
        0.0
    };
    let wc = if seated { num(v, "wc").round() } else { 0.0 };
    let comp = if seated { num(v, "comp").round() } else { 0.0 };
    let usable = gross - unusable + wc + comp;
    let capacity = (usable * frac(v, "P") * frac(v, "S") + 1e-9).floor();
    let att = match v.get("attend").and_then(|x| x.as_f64()) {
        Some(a) if a.is_finite() => a.clamp(0.0, 100.0),
        _ => 100.0,
    };
    (capacity * att / 100.0).round().max(0.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn area_count_rounds_up() {
        let r = Room {
            pts: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.5], [0.0, 10.5]],
            factor: 10.0,
            ..Default::default()
        };
        assert_eq!(room_load(&r), 11);
    }
    #[test]
    fn rows_of_seats() {
        let v: serde_json::Map<String, Value> = serde_json::from_str(
            r#"{"rows":20,"perRow":28,"wc":2,"comp":2,"P":1,"S":1,"attend":100}"#,
        )
        .unwrap();
        assert_eq!(seating_present("rows", &v, 0.0), 564);
    }
}
