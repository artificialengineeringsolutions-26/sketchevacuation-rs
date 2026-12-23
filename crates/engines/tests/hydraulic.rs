use es_core::Model;
use es_engines::hydraulic;

/// One 10 × 10 m room of 100 people (1 m² each) with a 1.0 m exit: the exit passes
/// 1.32 × (1.0 − 2 × 0.15) = 0.924 p/s, so the last person leaves about 100 / 0.924 = 108 s after the first arrives.
#[test]
fn one_room_one_exit() {
    let m = Model::from_json(
        r#"{"floors":[{"id":"f","name":"G","z":0}],
      "rooms":[{"id":"r","floor":"f","name":"Hall","pts":[[0,0],[10,0],[10,10],[0,10]],"factor":1}],
      "exits":[{"id":"e","floor":"f","name":"Exit","a":[4.5,10],"b":[5.5,10]}],
      "params":{"flow":1.32,"boundary":0.15,"refSpeed":1.19}}"#,
    )
    .unwrap();
    let r = hydraulic::run(&m);
    assert_eq!(r.people, 100);
    let walk = 5.0 / 1.19;
    let expect = walk + 100.0 / 0.924;
    assert!((r.time - expect).abs() < 1.0, "{} vs {}", r.time, expect);
}

/// The web app's two-storey sample. Its SFPE agent run takes 172.7 s (engine.js, seed 1); the hand
/// calculation must be within 10 % of it.
#[test]
fn sample_building_close_to_web_sfpe() {
    let m = Model::from_json(include_str!("data/sample.json")).unwrap();
    let r = hydraulic::run(&m);
    assert_eq!(r.people, 416);
    assert!((r.time - 172.7).abs() / 172.7 < 0.10, "{}", r.time);
}

/// A 20-storey office with two scissor-free switchback stairs built by the high-rise quick setup.
/// Web app: SFPE agents 927 s, steering 839 s.
#[test]
fn twenty_storeys_close_to_web_sfpe() {
    let m = Model::from_json(include_str!("data/highrise20.json")).unwrap();
    let r = hydraulic::run(&m);
    assert_eq!(r.people, 1600);
    assert!((r.time - 927.0).abs() / 927.0 < 0.10, "{}", r.time);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn round_trip_keeps_web_fields() {
    let text = include_str!("data/sample.json");
    let m = Model::from_json(text).unwrap();
    let back = m.to_project_json("x");
    let m2 = Model::from_json(&back).unwrap();
    assert_eq!(m2.rooms.len(), m.rooms.len());
    let v: serde_json::Value = serde_json::from_str(&back).unwrap();
    // fields the Rust model does not name are kept (profile of a room, its mix, etc.)
    assert!(v["model"]["rooms"][0].get("profile").is_some());
    assert!(v["model"]["rooms"][0].get("over_ride").is_none());
}

/// The Rust high-rise quick setup gives the same building as the web app's (20 storeys, two cores):
/// same people and, run through the hand calculation, the same time as the web-built model.
#[test]
fn rust_highrise_matches_web_highrise() {
    let base = Model::from_json(include_str!("data/highrise20.json")).unwrap();
    let b = es_core::highrise::build(
        &es_core::highrise::Options {
            storeys: 20,
            ..Default::default()
        },
        &base,
    );
    let r = hydraulic::run(&b.model);
    let w = hydraulic::run(&base);
    assert_eq!(r.people, w.people);
    assert!((r.time - w.time).abs() < 1.0, "{} vs {}", r.time, w.time);
}
