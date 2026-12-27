//! A web-saved stadium run here against the web app's own engine (figures from engine.js of web version
//! 1797995041-31cb run in node on the same project, SFPE agents, 604 people in one sketched stand).
use es_core::Model;
use es_engines::{agents, exit_need, hydraulic, seated};

fn project() -> (Model, serde_json::Value) {
    let d = format!("{}/tests/data/stadium", env!("CARGO_MANIFEST_DIR"));
    let m =
        Model::from_json(&std::fs::read_to_string(format!("{d}/sketch_small_run.json")).unwrap())
            .unwrap();
    let e = serde_json::from_str(
        &std::fs::read_to_string(format!("{d}/sketch_small_run_expected.json")).unwrap(),
    )
    .unwrap();
    (m, e)
}
fn check(s: &agents::Sim, w: &serde_json::Value, what: &str) {
    let r = s.summary();
    let n = |k: &str| w[k].as_f64().unwrap();
    assert_eq!(
        (r.total as f64, r.out as f64),
        (n("total"), n("out")),
        "{what}: people"
    );
    assert!(
        (r.time - n("time")).abs() < 0.05,
        "{what}: time {} vs web {}",
        r.time,
        n("time")
    );
    assert!(
        (r.avg_time - n("avgTime")).abs() < 0.05,
        "{what}: average {} vs web {}",
        r.avg_time,
        n("avgTime")
    );
    assert!(
        (r.max_travel - n("maxTravel")).abs() < 0.05,
        "{what}: travel {} vs web {}",
        r.max_travel,
        n("maxTravel")
    );
}

/// Everyone starts at a seat, as in the web app: the same time, average time and longest walk (294.4 s).
#[test]
fn seated_stand_matches_the_web_app() {
    let (m, e) = project();
    assert!(seated::has_seats(&m) && seated::plain(&m));
    let (s, used) = seated::run(&m, 3000.0).unwrap();
    assert!(used);
    check(&s, &e["run"]["seated"], "seated");
}
/// The engine's own start (no seats) still matches the web engine run the same way (242.1 s): the engine is
/// unchanged, and the difference between the two figures is what starting at seats is worth.
#[test]
fn unseated_stand_matches_the_web_engine() {
    let (m, e) = project();
    let s = agents::run(&m, 3000.0).unwrap();
    check(&s, &e["run"]["unseated"], "not seated");
}
/// A stadium with an optional feature is not seated here, and says so.
#[test]
fn stadium_with_features_is_started_by_the_engine_and_warns() {
    let (mut m, _) = project();
    m.extra.insert("people".into(), serde_json::json!([{ "id": "q1", "x": 0.0, "y": -10.6, "floor": m.floors[0].id, "profile": m.profiles[0].id }]));
    assert!(!seated::plain(&m));
    let (s, used) = seated::start(&m).unwrap();
    assert!(!used);
    assert!(s.warnings.iter().any(|w| w == seated::NOT_SEATED));
    // and a building with no seat blocks goes straight to the engine, no warning
    let b = Model::from_json(
        &std::fs::read_to_string(format!(
            "{}/tests/data/sample.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    let (s, used) = seated::start(&b).unwrap();
    assert!(!used && !s.warnings.iter().any(|w| w == seated::NOT_SEATED));
}

/// The caution stands beside the time and on the first line of every export of a run that did not start at the seats,
/// and nowhere else.
#[test]
fn an_unseated_stadium_run_carries_the_caution_into_every_export() {
    let (m, _) = project();
    let (seated_run, _) = seated::start(&m).unwrap();
    assert_eq!(seated::caution(&seated_run), None);
    assert_eq!(seated::export(&seated_run, "a,b\n".into()), "a,b\n");
    let mut m2 = m.clone();
    m2.extra.insert("people".into(), serde_json::json!([{ "id": "q1", "x": 0.0, "y": -10.6, "floor": m.floors[0].id, "profile": m.profiles[0].id }]));
    let (s, _) = seated::start(&m2).unwrap();
    assert_eq!(seated::caution(&s), Some(seated::TIME_TOO_SHORT));
    let (d, r, p) = s.history_csv(&[]);
    for csv in [d, r, p] {
        let out = seated::export(&s, csv.clone());
        assert!(out.starts_with("\"THIS TIME IS LIKELY TO BE TOO SHORT"));
        assert!(out.ends_with(&csv));
    }
}

/// Steering times can come out on either side of the seated time, so its caution does not say "too short".
#[test]
fn an_unseated_steering_run_does_not_claim_a_direction() {
    let (mut m, _) = project();
    m.params.mode = "steering".into();
    m.extra.insert("people".into(), serde_json::json!([{ "id": "q1", "x": 0.0, "y": -10.6, "floor": m.floors[0].id, "profile": m.profiles[0].id }]));
    let (s, used) = seated::start(&m).unwrap();
    assert!(!used && !s.g.sfpe);
    assert_eq!(seated::caution(&s), Some(seated::TIME_NOT_SEATED));
}
/// The hand calculation of the stand is about a third shorter than the run from the seats (198.2 s against 294.4 s),
/// so its result carries the caution, in the object that is saved as JSON too. The sample building has none.
#[test]
fn the_hand_calculation_says_it_leaves_the_seats_out() {
    let (m, e) = project();
    let r = hydraulic::run(&m);
    assert!((r.time - 198.2).abs() < 0.1, "{}", r.time);
    assert!(r.time < 0.7 * e["run"]["seated"]["time"].as_f64().unwrap());
    assert_eq!(r.caution, Some(seated::HAND_LEAVES_SEATS_OUT));
    let v = serde_json::to_value(&r).unwrap();
    assert!(v["caution"].as_str().unwrap().contains("TOO SHORT"));
    let sample = include_str!("data/sample.json");
    let mut b = Model::from_json(sample).unwrap();
    assert_eq!(hydraulic::run(&b).caution, None);
    // a room counted by its seats, with no seat block, is seated too; a standing terrace is not
    for (kind, seated) in [
        ("seats", true),
        ("rows", true),
        ("bench", true),
        ("standing", false),
    ] {
        b.rooms[0].seating = Some(es_core::model::Seating {
            kind: kind.into(),
            v: serde_json::from_str(r#"{"seats":20,"rows":4,"perRow":5}"#).unwrap(),
        });
        assert_eq!(hydraulic::run(&b).caution.is_some(), seated, "{kind}");
    }
}
/// The exit-width report: with no finished run its widths come from the number of people alone, and it says so on the
/// first line of its file; from a seated run it needs no caution.
#[test]
fn the_exit_width_report_says_when_it_leaves_the_seats_out() {
    let (m, _) = project();
    let need = |s: Option<&agents::Sim>| {
        let r = exit_need::exit_need(&m, s, 480.0, false);
        (seated::widths_caution(&m, &r, s), exit_need::csv(&r))
    };
    let (c, csv) = need(None);
    assert_eq!(c, Some(seated::WIDTHS_LEAVE_SEATS_OUT));
    assert!(seated::with_caution(c, csv).starts_with("\"THESE WIDTHS ARE LIKELY TO BE TOO SMALL"));
    // a run that has only started gives no figures yet
    let (s, _) = seated::start(&m).unwrap();
    assert_eq!(need(Some(&s)).0, Some(seated::WIDTHS_LEAVE_SEATS_OUT));
    let (s, _) = seated::run(&m, 3000.0).unwrap();
    assert_eq!(need(Some(&s)).0, None);
}
