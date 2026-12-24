//! Minimum exit width for a target time. SFPE hand calculation, as in the web app's report: an opening passes
//! (flow per metre) × (effective width), where the effective width is the clear width less the boundary layer
//! each side. To pass N people in the time left after the first person arrives,
//! effective width = N / (flow × time). Stairs use the SFPE flow for their riser and going.
//! The flow and boundary layer come from the project's run settings (`params.flow`, `params.boundary`).
use crate::agents::Sim;
use es_core::{loads, people, sfpe, Model};

pub struct Row {
    pub kind: &'static str,
    pub name: String,
    pub w: f64,
    /// people through it in the last run (None before a run)
    pub n: Option<u32>,
    pub last: Option<f64>,
    /// minimum clear width, m; infinite when the first person arrives after the target time
    pub need: Option<f64>,
}
pub struct Need {
    pub t: f64,
    pub n: usize,
    pub flow: f64,
    pub bl: f64,
    pub has_run: bool,
    pub rows: Vec<Row>,
    pub provided: f64,
    pub need_eff: f64,
    pub exits: usize,
    pub total: usize,
    pub discount: bool,
}
/// Everyone the project holds before a run: room loads, people placed one by one in a room, and arrivals.
pub fn total_load(m: &Model) -> usize {
    let placed = people::list(m).len() - people::counts(m).1;
    let arrivals: usize = m
        .rooms
        .iter()
        .map(|r| {
            r.extra
                .get("arrivals")
                .and_then(|a| a.get("count"))
                .and_then(|c| c.as_f64())
                .filter(|c| *c > 0.0)
                .map(|c| c as usize)
                .unwrap_or(0)
        })
        .sum();
    m.rooms
        .iter()
        .map(|r| loads::room_load(r) as usize)
        .sum::<usize>()
        + placed
        + arrivals
}
/// `target_s`: everyone out within this many seconds. `discount`: leave the widest exit out (assume it is blocked).
pub fn exit_need(m: &Model, sim: Option<&Sim>, target_s: f64, discount: bool) -> Need {
    let t = target_s.max(1.0);
    // the same fall-backs as the web app when a project carries no value
    let flow = if m.params.flow > 0.0 {
        m.params.flow
    } else {
        1.32
    };
    let bl = if m.params.boundary >= 0.0 {
        m.params.boundary
    } else {
        0.15
    };
    let sim = sim.filter(|s| s.done);
    let n = sim.map(|s| s.n).unwrap_or_else(|| total_load(m));
    let eff = |w: f64| (w - 2.0 * bl).max(0.0);
    let need = |n: f64, t0: f64, f: f64| {
        let left = t - t0;
        if left > 0.0 {
            n / (f * left) + 2.0 * bl
        } else {
            f64::INFINITY
        }
    };
    struct Ex {
        name: String,
        w: f64,
        n: Option<u32>,
        first: f64,
        last: Option<f64>,
    }
    let ex: Vec<Ex> = m
        .exits
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let g = sim.and_then(|s| s.g.exits.get(i));
            Ex {
                name: if e.name.is_empty() {
                    format!("Exit {}", i + 1)
                } else {
                    e.name.clone()
                },
                w: (e.b[0] - e.a[0]).hypot(e.b[1] - e.a[1]),
                n: g.map(|o| o.count),
                first: g.map(|o| o.first.max(0.0)).unwrap_or(0.0),
                last: g.map(|o| o.last),
            }
        })
        .collect();
    let mut widest = 0;
    for (i, e) in ex.iter().enumerate() {
        if e.w > ex[widest].w {
            widest = i;
        }
    }
    let disc = discount && ex.len() > 1;
    let used: Vec<&Ex> = ex
        .iter()
        .enumerate()
        .filter(|(i, _)| !(disc && *i == widest))
        .map(|(_, e)| e)
        .collect();
    let provided = used.iter().map(|e| eff(e.w)).sum();
    let mut rows: Vec<Row> = ex
        .iter()
        .map(|e| Row {
            kind: "Exit",
            name: e.name.clone(),
            w: e.w,
            n: e.n,
            last: e.last,
            need: e.n.map(|k| need(k as f64, e.first, flow)),
        })
        .collect();
    if let Some(s) = sim {
        for (i, l) in s.g.links.iter().enumerate() {
            let Some((k, first, last, kk, ramp)) = l.use_for_need() else {
                continue;
            };
            let name = if !l.name.is_empty() {
                l.name.clone()
            } else {
                m.links
                    .get(i)
                    .map(|q| q.name.clone())
                    .filter(|q| !q.is_empty())
                    .unwrap_or_else(|| format!("Stair {}", i + 1))
            };
            rows.push(Row {
                kind: if ramp { "Ramp" } else { "Stair" },
                name,
                w: l.width,
                n: Some(k),
                last: Some(last),
                need: Some(need(k as f64, first, sfpe::specific_flow(1.9, kk))),
            });
        }
    }
    Need {
        t,
        n,
        flow,
        bl,
        has_run: sim.is_some(),
        rows,
        provided,
        need_eff: n as f64 / (flow * t),
        exits: used.len(),
        total: ex.len(),
        discount: disc,
    }
}
/// What a row's result reads: too narrow, wide enough but reached late, or fine.
pub fn verdict(q: &Row, t: f64) -> &'static str {
    match (q.need, q.n) {
        (None, _) | (_, Some(0)) => "",
        (Some(nd), _) if q.w + 1e-9 < nd => "Too narrow",
        _ if q.last.is_some_and(|l| l > t) => "Wide enough, but late in the run",
        _ => "OK",
    }
}
/// The table as CSV, in the web app's layout.
pub fn csv(r: &Need) -> String {
    let f = |v: f64| {
        if v.is_infinite() {
            "not possible".to_string()
        } else {
            format!("{v:.2}")
        }
    };
    let mut l: Vec<Vec<String>> = vec![
        vec!["SketchEvacuation: minimum exit width for a target time".into()],
        vec!["Target time (s)".into(), format!("{}", r.t)],
        vec!["People".into(), format!("{}", r.n)],
        vec![
            "Flow (p/s per m effective width)".into(),
            format!("{}", r.flow),
        ],
        vec!["Boundary layer each side (m)".into(), format!("{}", r.bl)],
        vec!["Total effective width needed (m)".into(), f(r.need_eff)],
        vec!["Total effective width provided (m)".into(), f(r.provided)],
        if r.discount {
            vec!["Widest exit discounted".into(), "yes".into()]
        } else {
            vec![]
        },
        vec![],
        [
            "Type",
            "Name",
            "Width now (m)",
            "People in the last run",
            "Last through (s)",
            "Minimum clear width (m)",
            "Result",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    ];
    for q in &r.rows {
        l.push(vec![
            q.kind.into(),
            q.name.clone(),
            f(q.w),
            q.n.map(|n| n.to_string()).unwrap_or_default(),
            q.last.map(|v| format!("{v:.1}")).unwrap_or_default(),
            q.need.map(f).unwrap_or_default(),
            verdict(q, r.t).into(),
        ]);
    }
    l.iter()
        .map(|a| {
            a.iter()
                .map(|c| {
                    if c.contains(['"', ',', '\n']) {
                        format!("\"{}\"", c.replace('"', "\"\""))
                    } else {
                        c.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("\n")
}
