//! The stadium generator and the stadium sketch must give what the web app gives.
//!
//! `tests/data/stadium/*.json` are projects written by the web app's own code (stadium.js, data.js and engine.js of
//! web version 1797995041-31cb, run in node by the steps of app.js `buildStadium`, `buildFromSketch` and
//! `serialise`); `*_expected.json` hold the web app's numbers for them: plan, summary, room loads, seat positions
//! and rake heights. `plan_cases.json` holds 96 inputs to `Stadium.plan` with its answers.
use es_core::stadium::{self, Options, Plan};
use es_core::{loads, Model};
use serde_json::Value;

fn data(name: &str) -> String {
    let p = format!("{}/tests/data/stadium/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}
fn json(name: &str) -> Value {
    serde_json::from_str(&data(name)).unwrap()
}
fn close(a: f64, b: f64, what: &str) {
    assert!(
        (a - b).abs() <= 1e-9 * (1.0 + b.abs()),
        "{what}: {a} vs web {b}"
    );
}
/// Two JSON values are the same, numbers to 1e-9. `null` and a missing key are the same (the web app writes
/// `"seating":null`, this app leaves the key out).
fn same(a: &Value, b: &Value, path: &str) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            close(x.as_f64().unwrap(), y.as_f64().unwrap(), path)
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{path}: length");
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                same(p, q, &format!("{path}[{i}]"));
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                same(
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    &format!("{path}.{k}"),
                );
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}
fn plan_same(p: &Plan, e: &Value, what: &str) {
    let n = |k: &str| e[k].as_f64().unwrap_or_else(|| panic!("{what}: no {k}"));
    for (k, v) in [
        ("S", p.s as f64),
        ("n", p.n as f64),
        ("w", p.w),
        ("d", p.d),
        ("rows", p.rows as f64),
        ("blocks", p.blocks as f64),
        ("seatsStand", p.seats_stand as f64),
        ("seats", p.seats as f64),
        ("target", p.target as f64),
        ("aisle", p.aisle),
        ("flowAisle", p.flow_aisle),
        ("lateral", p.lateral),
        ("L", p.l),
        ("D", p.dd),
        ("clear", p.clear),
        ("needClear", p.need_clear),
        ("riser", p.riser),
        ("slope", p.slope),
        ("steps", p.steps as f64),
        ("stepRise", p.step_rise),
        ("stepGo", p.step_go),
        ("frac", p.frac),
        ("served", p.served as f64),
        ("aisleCap", p.aisle_cap as f64),
        ("fieldL", p.field_l),
        ("fieldW", p.field_w),
        ("vomEvery", p.vom_every as f64),
        ("voms", p.voms as f64),
        ("height", p.height),
    ] {
        close(v, n(k), &format!("{what}: {k}"));
    }
    let strs = |k: &str| -> Vec<String> {
        e[k].as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(p.warn, strs("warn"), "{what}: warnings");
    assert_eq!(p.notes, strs("notes"), "{what}: notes");
    if let Some(lf) = e.get("Lf").and_then(|v| v.as_f64()) {
        close(p.lf.unwrap(), lf, &format!("{what}: Lf"));
    }
}

#[test]
fn plan_matches_the_web_app_on_96_inputs() {
    let cases = json("plan_cases.json");
    let cases = cases.as_array().unwrap();
    assert_eq!(cases.len(), 96);
    for (i, c) in cases.iter().enumerate() {
        let o: Options = serde_json::from_value(c["o"].clone()).unwrap();
        plan_same(&stadium::plan(&o), &c["p"], &format!("case {i}"));
    }
}

/// Rebuild the geometry here and require the rooms, doors, exits and seat rows the web app saved.
fn geometry_same(m: &Model, g: &stadium::Built, what: &str) {
    let v = |x: &dyn Fn() -> Value| x();
    same(
        &v(&|| serde_json::to_value(&g.rooms).unwrap()),
        &serde_json::to_value(&m.rooms).unwrap(),
        &format!("{what} rooms"),
    );
    same(
        &serde_json::to_value(&g.doors).unwrap(),
        &serde_json::to_value(&m.doors).unwrap(),
        &format!("{what} doors"),
    );
    same(
        &serde_json::to_value(&g.exits).unwrap(),
        &serde_json::to_value(&m.exits).unwrap(),
        &format!("{what} exits"),
    );
    same(
        &serde_json::to_value(&g.obstacles).unwrap(),
        &serde_json::to_value(&m.obstacles).unwrap(),
        &format!("{what} seat rows"),
    );
}
fn counter() -> impl FnMut() -> String {
    let mut k = 0;
    move || {
        k += 1;
        format!("u{k}")
    }
}
/// Room loads, seat positions and rake heights of a web-saved project against the web app's.
fn loads_and_seats(m: &Model, e: &Value, what: &str) {
    let ld: Vec<u32> = m.rooms.iter().map(loads::room_load).collect();
    let web: Vec<u32> = e["loads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(ld, web, "{what}: people per room");
    assert_eq!(
        ld.iter().sum::<u32>() as u64,
        e["total"].as_u64().unwrap(),
        "{what}: people"
    );
    let fi = |id: &str| m.floor_index(id).unwrap_or(0);
    let mut k = 0.37_f64;
    let mut rnd = move || {
        k = (k * 9301.0 + 0.2113).fract();
        k
    };
    let pos = stadium::seat_positions(&m.rooms, &ld, &fi, &mut rnd);
    assert_eq!(
        pos.len() as u64,
        e["seatCount"].as_u64().unwrap(),
        "{what}: start positions"
    );
    assert_eq!(
        pos.iter().filter(|p| p.is_none()).count() as u64,
        e["seatNull"].as_u64().unwrap(),
        "{what}: people with no seat"
    );
    let full = m.rooms.iter().all(|r| {
        r.seating
            .as_ref()
            .and_then(|s| s.v.get("attend"))
            .and_then(|a| a.as_f64())
            .unwrap_or(100.0)
            >= 100.0
    });
    if full {
        // everyone present: person k sits at seat k, exactly as in the web app
        let step = e["seatStep"].as_u64().unwrap() as usize;
        for (j, w) in e["seats"].as_array().unwrap().iter().enumerate() {
            match (&pos[j * step], w) {
                (None, Value::Null) => {}
                (Some(p), Value::Array(q)) => {
                    for c in 0..3 {
                        close(
                            p[c],
                            q[c].as_f64().unwrap(),
                            &format!("{what}: seat {} [{c}]", j * step),
                        );
                    }
                }
                (a, b) => panic!("{what}: seat {}: {a:?} vs web {b}", j * step),
            }
        }
    } else {
        // below full attendance the web app picks seats at random: here every person must be on a seat of their
        // own block, no two on one seat
        let all = stadium::seat_positions(
            &m.rooms,
            &m.rooms
                .iter()
                .map(|r| {
                    let s = r.seating.as_ref();
                    let n = |k: &str| {
                        s.and_then(|s| s.v.get(k))
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                    };
                    if stadium::is_seat_block(r) {
                        (n("rows") * n("perRow")) as u32
                    } else {
                        0
                    }
                })
                .collect::<Vec<_>>(),
            &fi,
            &mut || 0.5,
        );
        let key = |p: &[f64; 3]| ((p[0] * 1e6).round() as i64, (p[1] * 1e6).round() as i64);
        let seats: std::collections::HashSet<_> = all.iter().flatten().map(key).collect();
        let mut used = std::collections::HashSet::new();
        for p in pos.iter().flatten() {
            assert!(seats.contains(&key(p)), "{what}: a person is not on a seat");
            assert!(used.insert(key(p)), "{what}: two people on one seat");
        }
    }
    for z in e["rakeZ"].as_array().unwrap() {
        let r = &m.rooms[z[0].as_u64().unwrap() as usize];
        let f = |i: usize| z[i].as_f64().unwrap();
        close(
            stadium::rake_z(r, f(1), f(2)),
            f(3),
            &format!("{what}: rake height in {}", r.name),
        );
        let c = r.pts[2];
        close(
            stadium::rake_z(r, c[0], c[1]),
            f(4),
            &format!("{what}: rake height at the back of {}", r.name),
        );
    }
}

fn sketch_case(name: &str) -> (Model, Value) {
    let text = data(&format!("{name}.json"));
    let m = Model::from_json(&text).expect("the web-saved stadium opens");
    let e = json(&format!("{name}_expected.json"));
    let sk = stadium::sketch_of(&m).expect("the project carries its sketch");
    // the sketch reads back as the web app wrote it
    let raw: Value = serde_json::from_str(&text).unwrap();
    same(
        &stadium::sketch_value(&sk),
        &raw["model"]["sketch"],
        &format!("{name} sketch"),
    );
    // summary: seats, exits, warnings, every stand's plan, frame, gates and footprint
    let sm = stadium::sketch_summary(&sk, None);
    let es = &e["summary"];
    assert_eq!(sm.seats, es["seats"].as_u64().unwrap(), "{name}: seats");
    assert_eq!(
        (sm.wc, sm.comp),
        (es["wc"].as_u64().unwrap(), es["comp"].as_u64().unwrap()),
        "{name}: accessible places"
    );
    assert_eq!(
        sm.exits as u64,
        es["exits"].as_u64().unwrap(),
        "{name}: exits"
    );
    let warn: Vec<&str> = es["warn"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    assert_eq!(sm.warn, warn, "{name}: warnings");
    assert_eq!(sm.stands.len(), es["stands"].as_array().unwrap().len());
    for (s, w) in sm.stands.iter().zip(es["stands"].as_array().unwrap()) {
        let what = format!("{name} {}", sk.stands[s.ix].name);
        assert_eq!(sk.stands[s.ix].name, w["name"].as_str().unwrap());
        plan_same(&s.p, &w["p"], &what);
        same(
            &serde_json::json!({ "o": s.f.o, "u": s.f.u, "v": s.f.v }),
            &serde_json::json!({ "o": w["F"]["o"], "u": w["F"]["u"], "v": w["F"]["v"] }),
            &format!("{what} frame"),
        );
        same(
            &serde_json::json!([s.voms, s.tops, s.exits, s.poly]),
            &serde_json::json!([w["voms"], w["tops"], w["exits"], w["poly"]]),
            &format!("{what} gates and footprint"),
        );
    }
    // build it here: the same rooms, doors, exits and seat rows as in the saved project
    let mut uid = counter();
    let (g, _) = stadium::sketch_geometry(&sk, &mut uid, &m.floors[0].id, &m.profiles, 100.0, None);
    geometry_same(&m, &g, name);
    let c = &e["counts"];
    assert_eq!(
        (
            g.rooms.len() as u64,
            g.doors.len() as u64,
            g.exits.len() as u64,
            g.obstacles.len() as u64
        ),
        (
            c["rooms"].as_u64().unwrap(),
            c["doors"].as_u64().unwrap(),
            c["exits"].as_u64().unwrap(),
            c["obstacles"].as_u64().unwrap()
        )
    );
    loads_and_seats(&m, &e, name);
    // "Build the model" on a model that still has the web app's starting profiles gives the saved model again
    let mut m2 = m.clone();
    m2.rooms.clear();
    m2.profiles.retain(|p| !p.id.ends_with('w'));
    let sm2 = stadium::build_from_sketch(&mut m2, &sk, &mut counter());
    assert_eq!(sm2.seats, sm.seats);
    assert_eq!(m2.name, e["name"].as_str().unwrap(), "{name}: model name");
    same(
        &serde_json::to_value(&m2).unwrap(),
        &serde_json::to_value(&m).unwrap(),
        &format!("{name} rebuilt"),
    );
    (m, e)
}

#[test]
fn sketch_example_matches_the_web_app() {
    let (m, e) = sketch_case("sketch_example");
    // the web app's worked example: 1,680 + 1,680 + 840 + 840 seats and 20 accessible places
    assert_eq!(e["summary"]["seats"], 5040);
    assert_eq!(m.rooms.iter().map(loads::room_load).sum::<u32>(), 5060);
    // and the example made here is the sketch the web app's "Load the sketch example" makes
    assert_eq!(
        stadium::example_sketch("FIFA"),
        stadium::sketch_of(&m).unwrap()
    );
}
#[test]
fn sketch_at_an_angle_with_hand_set_gates_matches_the_web_app() {
    let (_, e) = sketch_case("sketch_oblique");
    let w = e["summary"]["warn"].as_array().unwrap();
    assert!(w
        .iter()
        .any(|t| t.as_str().unwrap().contains("has no exits")));
    assert!(w
        .iter()
        .any(|t| t.as_str().unwrap().contains("draw it longer")));
}
#[test]
fn small_sketched_stand_matches_the_web_app() {
    sketch_case("sketch_small_run");
}

fn generated_case(name: &str) {
    let m = Model::from_json(&data(&format!("{name}.json"))).expect("the web-saved stadium opens");
    let e = json(&format!("{name}_expected.json"));
    let o: Options = serde_json::from_value(e["options"].clone()).unwrap();
    let p = stadium::plan(&o);
    plan_same(&p, &e["plan"], name);
    let g = stadium::geometry(&p, &o, &mut counter(), &m.floors[0].id, &m.profiles);
    geometry_same(&m, &g, name);
    loads_and_seats(&m, &e, name);
    let mut m2 = m.clone();
    m2.rooms.clear();
    m2.profiles.retain(|q| !q.id.ends_with('w'));
    stadium::build_generated(&mut m2, &o, &mut counter());
    assert_eq!(m2.name, e["name"].as_str().unwrap());
    same(
        &serde_json::to_value(&m2).unwrap(),
        &serde_json::to_value(&m).unwrap(),
        &format!("{name} rebuilt"),
    );
}
#[test]
fn generated_10000_seats_matches_the_web_app() {
    generated_case("generated_10000");
}
#[test]
fn generated_four_stands_matches_the_web_app() {
    generated_case("generated_4stands");
}

/// A stadium built here, saved and opened again keeps its sketch, seats and geometry (and the file is one the
/// web app reads: same keys, `override` and `seating` as it writes them).
#[test]
fn saved_stadium_opens_again() {
    let m = Model::from_json(&data("sketch_oblique.json")).unwrap();
    let saved = m.to_project_json("t");
    let m2 = Model::from_json(&saved).unwrap();
    same(
        &serde_json::to_value(&m2).unwrap(),
        &serde_json::to_value(&m).unwrap(),
        "saved",
    );
    assert_eq!(stadium::sketch_of(&m2), stadium::sketch_of(&m));
    let v: Value = serde_json::from_str(&saved).unwrap();
    assert!(v["model"]["rooms"][1]["rake"]["d"].is_number());
    assert_eq!(v["model"]["rooms"][2]["stadium"], "block");
    assert_eq!(v["model"]["rooms"][2]["seating"]["type"], "rows");
    // damaged sketches do not stop a project opening
    for bad in [
        r#"{"stands":"x"}"#,
        r#"[]"#,
        r#"{"rule":7,"field":{"x0":"a"},"stands":[{"a":[1],"b":[2,3]},{"a":[0,0],"b":["9","0"],"rows":"1e9","gates":{"vom":{"x":1,"2":0}}}]}"#,
    ] {
        let k: Value = serde_json::from_str(bad).unwrap();
        if let Some(sk) = stadium::clean_sketch(Some(&k)) {
            assert_eq!(sk.rule, "FIFA");
            for s in &sk.stands {
                assert!(s.rows <= 300);
            }
            stadium::sketch_summary(&sk, None);
        }
    }
}

/// Until Fire Protection Codes has checked them, every design rule is shown with [VERIFY] in front.
#[test]
fn design_rules_are_shown_as_unchecked() {
    for r in &es_core::stadium::RULES {
        assert!(r.note().starts_with("[VERIFY]") && r.note().ends_with(r.src));
    }
}
