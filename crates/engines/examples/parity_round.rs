//! One round of the Pathfinder comparison, in the report's format: case, Pathfinder mean (SD), before (SD),
//! after (SD), gap before and after, and the keep rule (`es_engines::parity::judge`).
//!
//! "Before" is the engine as it is. "After" is the same engine with run settings changed, given as JSON:
//!     cargo run --release -p es-engines --example parity_round -- '{"minFrac":0.15}'
//! A change to the engine's code is judged by running this on each version and comparing the "before" columns.
//! Only outputs are compared: the Pathfinder figures are AES's own exit times, numbers only.
use es_core::Model;
use es_engines::parity::{discharge, judge, mean, sd};
use serde_json::Value;

const KEYS: [&str; 8] = ["S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"];

fn times(dir: &str, key: &str, over: &Value) -> Vec<f64> {
    let mut m =
        Model::from_json(&std::fs::read_to_string(format!("{dir}/{key}.json")).unwrap()).unwrap();
    for (k, v) in over.as_object().expect("settings as a JSON object") {
        m.params.extra.insert(k.clone(), v.clone());
    }
    (1..=10)
        .map(|s| discharge(&m, s, 1500.0).unwrap().time)
        .collect()
}

fn main() {
    let over: Value = serde_json::from_str(&std::env::args().nth(1).unwrap_or("{}".into()))
        .expect("settings as JSON");
    let dir = format!("{}/tests/data/pathfinder", env!("CARGO_MANIFEST_DIR"));
    let cases: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/cases.json")).unwrap())
            .unwrap();
    let none = Value::Object(Default::default());
    let res: Vec<(Vec<f64>, Vec<f64>)> = std::thread::scope(|s| {
        let hs: Vec<_> = KEYS
            .iter()
            .map(|&k| {
                let (dir, over, none) = (&dir, &over, &none);
                s.spawn(move || (times(dir, k, none), times(dir, k, over)))
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    println!(
        "| Case | Pathfinder s (SD) | Before s (SD) | After s (SD) | Gap before | Gap after |"
    );
    println!("|---|---|---|---|---|---|");
    let (mut gb, mut ga) = (vec![], vec![]);
    for (k, (b, a)) in KEYS.iter().zip(&res) {
        let pf: Vec<f64> = cases[k]["pathfinder"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect();
        let (p, mb, ma) = (mean(&pf), mean(b), mean(a));
        gb.push(100.0 * (mb / p - 1.0));
        ga.push(100.0 * (ma / p - 1.0));
        println!(
            "| {k} | {p:.1} ({:.1}) | {mb:.1} ({:.1}) | {ma:.1} ({:.1}) | {:+.1}% | {:+.1}% |",
            sd(&pf),
            sd(b),
            sd(a),
            gb.last().unwrap(),
            ga.last().unwrap()
        );
    }
    let j = judge(&gb, &ga);
    let (wi, wp) = j.worst.unwrap();
    println!(
        "\nMean |gap|: {:.2}% before, {:.2}% after. Most worsened: {} by {wp:+.1} points. Keep: {}.",
        j.mean_before,
        j.mean_after,
        KEYS[wi],
        if j.keep { "yes" } else { "no" }
    );
}
