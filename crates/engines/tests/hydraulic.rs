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

/// The People tool's test model with the 449 people its clicks place: (before, after).
fn with_placed_people() -> (Model, Model) {
    let e: serde_json::Value =
        serde_json::from_str(include_str!("../../core/tests/data/people_web.json")).unwrap();
    let before = Model::from_json(&e["before"].to_string()).unwrap();
    let mut after = before.clone();
    after.extra.insert("people".into(), e["people"].clone());
    (before, after)
}
/// Room loads 416 and 449 placed: every engine must run 865. The hand calculation used to run 416 without a word.
#[test]
fn placed_people_are_in_the_hand_calculation() {
    let (before, after) = with_placed_people();
    let (a, b) = (hydraulic::run(&before), hydraulic::run(&after));
    assert_eq!((a.people, b.people), (416, 865));
    assert!((b.out - 865.0).abs() < 1e-3, "{} out", b.out);
    // twice the people through the same openings takes longer
    assert!(b.time > a.time + 10.0, "{} s then {} s", a.time, b.time);
    println!("hand calculation: {:.1} s then {:.1} s", a.time, b.time);
}
#[test]
fn placed_people_are_in_both_agent_engines() {
    let (_, after) = with_placed_people();
    let hand = hydraulic::run(&after).people as usize;
    for mode in ["sfpe", "steering"] {
        let mut m = after.clone();
        m.params.mode = mode.into();
        assert_eq!(es_engines::agents::start(&m).unwrap().n, hand, "{mode}");
    }
}
/// 100 people by the room's load and 50 placed in it leave as 150 people by the load would.
#[test]
fn placed_people_count_as_room_load() {
    let text = |over: u32| {
        format!(
            r#"{{"floors":[{{"id":"f","name":"G","z":0}}],
      "rooms":[{{"id":"r","floor":"f","name":"Hall","pts":[[0,0],[10,0],[10,10],[0,10]],"factor":1,"over_ride":{over}}}],
      "exits":[{{"id":"e","floor":"f","name":"Exit","a":[4.5,10],"b":[5.5,10]}}],
      "params":{{"flow":1.32,"boundary":0.15,"refSpeed":1.19}}}}"#
        )
    };
    let mut m = Model::from_json(&text(100)).unwrap();
    let people: Vec<_> = (0..50)
        .map(|k| serde_json::json!({"id": format!("p{k}"), "floor": "f", "x": 1.0 + (k % 10) as f64 * 0.8, "y": 1.0 + (k / 10) as f64 * 0.8}))
        .collect();
    m.extra.insert("people".into(), people.into());
    let r = hydraulic::run(&m);
    let w = hydraulic::run(&Model::from_json(&text(150)).unwrap());
    assert_eq!((r.people, w.people), (150, 150));
    assert_eq!(r.time, w.time);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}
#[test]
fn people_left_out_of_the_hand_calculation_are_named() {
    let mut m = Model::from_json(include_str!("data/sample.json")).unwrap();
    let f = m.floors[0].id.clone();
    m.extra.insert(
        "people".into(),
        serde_json::json!([{"id":"p1","floor":f,"x":-500.0,"y":-500.0}]),
    );
    m.rooms[0].extra.insert(
        "arrivals".into(),
        serde_json::json!({"count": 30, "rate": 1}),
    );
    let r = hydraulic::run(&m);
    assert_eq!(r.people, 416);
    let has = |t: &str| r.warnings.iter().any(|w| w.contains(t));
    assert!(
        has("1 placed person stands outside every room"),
        "{:?}",
        r.warnings
    );
    assert!(
        has("30 people who arrive during the run"),
        "{:?}",
        r.warnings
    );
}

/// Two exits equally near: everyone goes to one of them, and the result says so. One of them nearer: no warning.
#[test]
fn two_exits_equally_near_are_reported() {
    let hall = |x: f64| {
        Model::from_json(&format!(
            r#"{{"floors":[{{"id":"f","name":"G","z":0}}],
      "rooms":[{{"id":"r","floor":"f","name":"Hall","pts":[[0,0],[10,0],[10,10],[0,10]],"factor":2.5}}],
      "exits":[{{"id":"e1","floor":"f","name":"Exit 1","a":[0,4.5],"b":[0,5.5]}},
               {{"id":"e2","floor":"f","name":"Exit 2","a":[{x},10],"b":[{},10]}}],
      "params":{{"flow":1.32,"boundary":0.15,"refSpeed":1.19}}}}"#,
            x + 1.0
        ))
        .unwrap()
    };
    let tie = |r: &hydraulic::Result| {
        r.warnings
            .iter()
            .any(|w| w.starts_with("40 people (Hall) have two or more exits equally near"))
    };
    let r = hydraulic::run(&hall(4.5));
    assert_eq!(r.openings.len(), 1, "everyone goes to one exit");
    assert!(tie(&r), "{:?}", r.warnings);
    let r = hydraulic::run(&hall(8.5));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// An exit no wider than its boundary layers still passes people here, so the result must say so.
#[test]
fn openings_too_narrow_to_rely_on_are_named() {
    let hall = |w: f64| {
        hydraulic::run(
            &Model::from_json(&format!(
                r#"{{"floors":[{{"id":"f","name":"G","z":0}}],
      "rooms":[{{"id":"r","floor":"f","name":"Hall","pts":[[0,0],[10,0],[10,10],[0,10]],"factor":1}}],
      "exits":[{{"id":"e","floor":"f","name":"Exit","a":[4.5,10],"b":[{},10]}}],
      "params":{{"flow":1.32,"boundary":0.15,"refSpeed":1.19}}}}"#,
                4.5 + w
            ))
            .unwrap(),
        )
    };
    let said = |r: &hydraulic::Result| {
        r.warnings
            .iter()
            .any(|w| w.starts_with("Too narrow to rely on: Exit ("))
    };
    for w in [0.2, 0.3, 0.49] {
        let r = hall(w);
        assert!(r.out > 99.9 && said(&r), "{w} m: {:?}", r.warnings);
    }
    for w in [0.5, 0.8] {
        assert!(hall(w).warnings.is_empty(), "{w} m");
    }
}
/// How many people each exit takes is always stated where there is a choice, an unused exit included.
#[test]
fn the_people_each_exit_takes_are_stated() {
    let (before, after) = with_placed_people();
    for m in [&before, &after] {
        let r = hydraulic::run(m);
        let t = r.exit_use.expect("the sample has more than one exit");
        for e in &m.exits {
            let n = r
                .openings
                .iter()
                .find(|o| o.name == e.name)
                .map(|o| o.people)
                .unwrap_or(0.0);
            assert!(t.contains(&format!("{} {n:.0}", e.name)), "{}: {t}", e.name);
        }
        assert!(t.contains("nobody moves to a shorter queue"));
    }
}
