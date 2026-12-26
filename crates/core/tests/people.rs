//! The People tool places the same block of people as the web app for the same clicks.
use es_core::{people, Model};
use serde_json::Value;

#[test]
fn clicks_place_the_same_people_as_the_web_app() {
    let e: Value = serde_json::from_str(include_str!("data/people_web.json")).unwrap();
    let mut m = Model::from_json(&e["before"].to_string()).unwrap();
    for c in e["clicks"].as_array().unwrap() {
        let w = [c["w"][0].as_f64().unwrap(), c["w"][1].as_f64().unwrap()];
        people::place(
            &mut m,
            c["floor"].as_str().unwrap(),
            w,
            c["n"].as_u64().unwrap() as usize,
            c["gap"].as_f64().unwrap(),
            c["profile"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(people::list(&m).len() as u64, c["total"].as_u64().unwrap());
    }
    let got = people::list(&m);
    let want = e["people"].as_array().unwrap();
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g.0, w["floor"].as_str().unwrap());
        assert!(
            (g.1 - w["x"].as_f64().unwrap()).abs() < 1e-9
                && (g.2 - w["y"].as_f64().unwrap()).abs() < 1e-9,
            "{g:?} vs {w}"
        );
        assert_eq!(g.3, w["profile"].as_str().unwrap());
    }
    let (per, lost) = people::counts(&m);
    assert_eq!(per.iter().sum::<usize>(), got.len());
    assert_eq!(lost, 0);
}
#[test]
fn a_click_outside_every_room_places_nobody() {
    let e: Value = serde_json::from_str(include_str!("data/people_web.json")).unwrap();
    let mut m = Model::from_json(&e["before"].to_string()).unwrap();
    let f = m.floors[0].id.clone();
    assert!(people::place(&mut m, &f, [-500.0, -500.0], 5, 0.7, "").is_err());
    assert!(people::list(&m).is_empty());
}
