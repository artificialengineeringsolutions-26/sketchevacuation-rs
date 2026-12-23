//! The Rust agent engines must give the same results as the web app's engine.js on its own test cases
//! (figures from `node test/engine.test.js`, 17 December 2026, after the steering refinements of that day).
use es_core::Model;
use es_engines::agents;

fn case(file: &str) -> agents::Sim {
    let p = format!("{}/tests/data/agents/{file}", env!("CARGO_MANIFEST_DIR"));
    let m = Model::from_json(&std::fs::read_to_string(&p).unwrap()).unwrap();
    agents::run(&m, 2000.0).unwrap()
}
fn check(file: &str, n: usize, time: f64, avg: f64, travel: f64) {
    let s = case(file);
    let r = s.summary();
    assert_eq!((r.total, r.out), (n, n), "{file}: people");
    assert!(
        (r.time - time).abs() < 0.05,
        "{file}: time {} vs web {time}",
        r.time
    );
    assert!(
        (r.avg_time - avg).abs() < 0.05,
        "{file}: average {} vs web {avg}",
        r.avg_time
    );
    assert!(
        (r.max_travel - travel).abs() < 0.05,
        "{file}: travel {} vs web {travel}",
        r.max_travel
    );
}

#[test]
fn sample_sfpe() {
    check("sample_sfpe.json", 416, 172.7, 51.5, 60.6);
}
#[test]
fn sample_steering() {
    check("sample_steering.json", 416, 160.4, 50.4, 81.2);
}
#[test]
fn stairwell_sfpe_max_flow() {
    check(
        "stairwell_sfpe_max-flow_manual_85_0_s.json",
        80,
        82.2,
        48.5,
        28.1,
    );
}
#[test]
fn stairwell_sfpe_calculated_flow() {
    check("stairwell_sfpe_calculated_flow.json", 80, 80.8, 47.3, 28.3);
}
#[test]
fn stairwell_steering() {
    check("stairwell_steering.json", 80, 92.6, 54.1, 48.8);
}
#[test]
fn hall_200_sfpe() {
    check(
        "hall-200_sfpe_hand_check_155_s.json",
        200,
        159.7,
        80.1,
        10.0,
    );
}
#[test]
fn escalator_down_steering() {
    check("escalator-down_steering.json", 30, 48.5, 35.8, 31.5);
}
#[test]
fn lift_only_steering() {
    check("lift-only_steering.json", 30, 97.0, 60.5, 18.1);
}
/// People placed one by one with the People tool (12 wheelchair users in Retail A, saved by the web app), on top of
/// the room loads: same people, profiles and times as the web app.
#[test]
fn placed_people_sfpe() {
    check("placed_people_sfpe.json", 428, 170.4, 49.6, 58.8);
}
#[test]
fn placed_people_steering() {
    check("placed_people_steering.json", 428, 158.4, 48.1, 83.0);
}
