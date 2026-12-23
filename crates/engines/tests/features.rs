//! Behaviours, assisted evacuation, groups, alarms, arrivals, smoke and scenarios: the Rust engine must give the
//! web app's results on the same projects (saved by the web app, results from its engine, 18 December 2026).
use es_core::Model;
use es_engines::agents;
use serde_json::Value;

fn check(name: &str) {
    let dir = format!("{}/tests/data/features", env!("CARGO_MANIFEST_DIR"));
    let exp: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/expected.json")).unwrap())
            .unwrap();
    let e = &exp[name];
    let m =
        Model::from_json(&std::fs::read_to_string(format!("{dir}/{name}.json")).unwrap()).unwrap();
    let s = agents::run(&m, 3000.0).unwrap();
    let r = s.summary();
    let f = |k: &str| e[k].as_f64().unwrap();
    assert_eq!(
        (r.total, r.out, r.parked, r.assisted),
        (
            f("n") as usize,
            f("out") as usize,
            f("parked") as usize,
            f("assisted") as usize
        ),
        "{name}: people"
    );
    assert!(
        (r.time - f("time")).abs() < 0.05,
        "{name}: time {} vs web {}",
        r.time,
        f("time")
    );
    assert!(
        (r.avg_time - f("avg")).abs() < 0.05,
        "{name}: average {} vs web {}",
        r.avg_time,
        f("avg")
    );
    assert!(
        (r.max_travel - f("travel")).abs() < 0.05,
        "{name}: travel {} vs web {}",
        r.max_travel,
        f("travel")
    );
    if let Some(fm) = e["fedMax"].as_f64() {
        let got = r.fed_max.expect("FED");
        assert!(
            (got - fm).abs() < 1e-4 + fm * 0.01,
            "{name}: FED {got} vs web {fm}"
        );
    }
    let ex: Vec<u32> = e["exits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    let got: Vec<u32> = s.g.exits.iter().map(|o| o.count).collect();
    assert_eq!(got, ex, "{name}: people per exit");
}

#[test]
fn behaviour_steering() {
    check("behaviour_steering");
}
#[test]
fn behaviour_sfpe() {
    check("behaviour_sfpe");
}
#[test]
fn assisted_steering() {
    check("assisted_steering");
}
#[test]
fn assisted_refuge_sfpe() {
    check("assisted_refuge_sfpe");
}
#[test]
fn groups_lognormal_sfpe() {
    check("groups_lognormal_sfpe");
}
#[test]
fn groups_steering() {
    check("groups_steering");
}
#[test]
fn arrivals_steering() {
    check("arrivals_steering");
}
#[test]
fn smoke_steering() {
    check("smoke_steering");
}
#[test]
fn scenario_sfpe() {
    check("scenario_sfpe");
}
