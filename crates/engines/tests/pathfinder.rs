//! The eight Pathfinder comparison cases of the web app's Verification page (S1 to S8), run here by the Rust
//! engine. `tests/data/pathfinder/` is written by `tools/pathfinder_cases.js` from the web app's own code:
//! one project per case, and `cases.json` with AES's Pathfinder exit times (numbers only) and the web engine's
//! exit time and "last ten out" time for seeds 1 to 10.
//!
//! What is required here is that the Rust engine equals the web engine run for run. The gap to Pathfinder is
//! reported, not asserted to a target: the test only pins today's figures so a change shows up.
use es_core::Model;
use es_engines::parity::{discharge, mean, sd, trace_opening, Discharge, OpeningTrace};
use serde_json::Value;

fn dir() -> String {
    format!("{}/tests/data/pathfinder", env!("CARGO_MANIFEST_DIR"))
}
fn cases() -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{}/cases.json", dir())).unwrap())
        .unwrap()
}
fn nums(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}
fn runs(key: &str) -> Vec<Discharge> {
    let m = Model::from_json(&std::fs::read_to_string(format!("{}/{key}.json", dir())).unwrap())
        .unwrap();
    (1..=10)
        .map(|s| discharge(&m, s, 1500.0).unwrap())
        .collect()
}
/// Every seed of a case: the same exit time and the same last-ten time as the web engine (0.05 s).
fn same_as_web(key: &str) -> (f64, f64) {
    let c = &cases()[key];
    let (web, web10, pf) = (
        nums(&c["web"]),
        nums(&c["web_last10"]),
        nums(&c["pathfinder"]),
    );
    let r = runs(key);
    for (i, d) in r.iter().enumerate() {
        assert_eq!(d.outs.len(), d.total, "{key} seed {}: everyone out", i + 1);
        assert!(
            (d.time - web[i]).abs() < 0.05,
            "{key} seed {}: {} vs web {}",
            i + 1,
            d.time,
            web[i]
        );
        let t10 = d.tail(10).unwrap();
        assert!(
            (t10 - web10[i]).abs() < 0.051,
            "{key} seed {}: last ten {t10} vs web {}",
            i + 1,
            web10[i]
        );
    }
    let t: Vec<f64> = r.iter().map(|d| d.time).collect();
    let gap = 100.0 * (mean(&t) / mean(&pf) - 1.0);
    println!(
        "{key}: Pathfinder {:.1} s (SD {:.1}), here {:.1} s (SD {:.1}), gap {gap:+.1}%, last ten {:.2} s",
        mean(&pf),
        sd(&pf),
        mean(&t),
        sd(&t),
        mean(&r.iter().map(|d| d.tail(10).unwrap()).collect::<Vec<_>>())
    );
    (mean(&t), gap)
}

macro_rules! case {
    ($name:ident, $key:literal) => {
        #[test]
        fn $name() {
            let (_, gap) = same_as_web($key);
            // the web app's own pass mark on its Verification page: within 10% of the Pathfinder mean
            assert!(
                gap.abs() <= 10.0,
                "{}: gap {gap:+.1}%. (S2, the 2 m door, is the known gap: +9.7% on 24 Dec 2026, so a small honest \
                 change to the engine can turn it red.)",
                $key
            );
        }
    };
}
case!(s1_one_door_1m, "S1");
case!(s2_one_door_2m, "S2");
case!(s3_two_exits, "S3");
case!(s4_corridor, "S4");
case!(s5_two_rooms_and_corridor, "S5");
case!(s6_screen_wall, "S6");
case!(s7_stair_1_22m, "S7");
case!(s8_stair_2m, "S8");

/// The discharge of each case, split into parts: when the first person leaves, the flow over each fifth of
/// the people, and the tail. Printed for the report (`cargo test --release --test pathfinder discharge_table
/// -- --ignored --nocapture`).
#[test]
#[ignore]
fn discharge_table() {
    println!("case | first out s | flow p/s by fifth of the people | last ten s | last five s | longest gap s");
    for key in ["S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"] {
        let r = runs(key);
        let n = r[0].total;
        let avg = |f: &dyn Fn(&Discharge) -> f64| mean(&r.iter().map(f).collect::<Vec<_>>());
        let fifths: Vec<String> = (0..5)
            .map(|q| {
                let (a, b) = ((q * n / 5).max(1), (q + 1) * n / 5);
                format!("{:.2}", avg(&|d| d.flow_between(a, b).unwrap()))
            })
            .collect();
        println!(
            "{key} | {:.2} | {} | {:.2} | {:.2} | {:.2}",
            avg(&|d| d.outs[0]),
            fifths.join(" "),
            avg(&|d| d.tail(10).unwrap()),
            avg(&|d| d.tail(5).unwrap()),
            avg(&|d| d.longest_gap(n / 2)),
        );
    }
}

/// S1 and S2 traced at their exit: S2's exit is x = 20, y 4.5 to 6.5; S1's is x = 20, y 5 to 6.
fn traces(key: &str) -> Vec<OpeningTrace> {
    let m = Model::from_json(&std::fs::read_to_string(format!("{}/{key}.json", dir())).unwrap())
        .unwrap();
    let (a, b) = match key {
        "S2" => ([20.0, 4.5], [20.0, 6.5]),
        _ => ([20.0, 5.0], [20.0, 6.0]),
    };
    (1..=10)
        .map(|s| trace_opening(&m, s, 1500.0, a, b, 10).unwrap())
        .collect()
}
/// The walking speed of the case's own profile, m/s.
fn walking_speed(key: &str) -> f64 {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{}/{key}.json", dir())).unwrap())
            .unwrap();
    let m = v.get("model").unwrap_or(&v);
    m["profiles"][0]["speed"].as_f64().unwrap()
}
/// Flow over the middle of the discharge (people 11 to n - 10) and over the last ten, p/s, means of 10 runs.
fn mid_and_tail(r: &[Discharge]) -> (f64, f64) {
    let n = r[0].total;
    let mid = mean(
        &r.iter()
            .map(|d| d.flow_between(11, n - 10).unwrap())
            .collect::<Vec<_>>(),
    );
    let tail = mean(
        &r.iter()
            .map(|d| 10.0 / d.tail(10).unwrap())
            .collect::<Vec<_>>(),
    );
    (mid, tail)
}

/// The 2 m door (S2), diagnosed (round 1, 24 Dec 2026). Tracing reads positions only, so the run is the engine's
/// own: the trace must give the same exit times as `discharge`. The figures that follow pin what was found, so a
/// change to the engine that moves them shows up here:
/// - the whole 2.0 m width is used (no quarter of it takes under 15% of the crossings);
/// - the tail is slow: the last ten leave at under 80% of the middle flow (Pathfinder's last ten: 3.3 s, about
///   the same rate as its middle, per the task's own figures);
/// - when ten are left, a third or more of them stand beside the door (outside its width, within 1 m of the
///   wall) and they move at under half a walking speed.
///
/// It passes only while the slow tail is there. When the 2 m door is fixed it fails: update the pinned figures then.
#[test]
fn s2_tail_is_still_slow_update_when_fixed() {
    const UPDATE: &str = "If the engine was changed on purpose, update the pinned figures.";
    let tr = traces("S2");
    let plain = runs("S2");
    for (t, d) in tr.iter().zip(&plain) {
        assert_eq!(t.discharge.outs, d.outs, "tracing changed the run");
        assert_eq!(t.tail.len(), 10);
    }
    let mut bins = vec![0usize; 4];
    for t in &tr {
        for (k, c) in t.crossing_bins(4).into_iter().enumerate() {
            bins[k] += c;
        }
    }
    let total: usize = bins.iter().sum();
    assert!(
        bins.iter().all(|&c| c * 100 >= 15 * total),
        "width use {bins:?}. {UPDATE}"
    );
    let ds: Vec<Discharge> = tr.iter().map(|t| t.discharge.clone()).collect();
    let (mid, tail) = mid_and_tail(&ds);
    assert!(
        tail < 0.8 * mid,
        "middle {mid:.2} p/s, last ten {tail:.2} p/s. {UPDATE}"
    );
    let beside = mean(&tr.iter().map(|t| t.beside(1.0)).collect::<Vec<_>>());
    let speed = mean(&tr.iter().map(|t| t.tail_speed()).collect::<Vec<_>>());
    assert!(beside >= 0.33, "beside the door {beside:.2}. {UPDATE}");
    let walk = walking_speed("S2");
    assert!(
        speed < 0.5 * walk,
        "tail speed {speed:.2} m/s, walking {walk} m/s. {UPDATE}"
    );
}

/// The table for the report (`cargo test --release --test pathfinder s2_tail_table -- --ignored --nocapture`).
#[test]
#[ignore]
fn s2_tail_table() {
    println!("case | crossings by quarter of the width | middle flow p/s | last-ten flow p/s | last ten s | beside the door | tail speed m/s | tail distance to the door line m");
    for key in ["S1", "S2"] {
        let tr = traces(key);
        let mut bins = vec![0usize; 4];
        for t in &tr {
            for (k, c) in t.crossing_bins(4).into_iter().enumerate() {
                bins[k] += c;
            }
        }
        let ds: Vec<Discharge> = tr.iter().map(|t| t.discharge.clone()).collect();
        let (mid, tail) = mid_and_tail(&ds);
        println!(
            "{key} | {bins:?} | {mid:.2} | {tail:.2} | {:.2} | {:.0}% | {:.2} | {:.2}",
            mean(&ds.iter().map(|d| d.tail(10).unwrap()).collect::<Vec<_>>()),
            100.0 * mean(&tr.iter().map(|t| t.beside(1.0)).collect::<Vec<_>>()),
            mean(&tr.iter().map(|t| t.tail_speed()).collect::<Vec<_>>()),
            mean(
                &tr.iter()
                    .flat_map(|t| t.tail.iter().map(|p| p.off))
                    .collect::<Vec<_>>()
            ),
        );
    }
}
