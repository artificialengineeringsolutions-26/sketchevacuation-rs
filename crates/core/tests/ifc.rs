//! The IFC reader gives the same result as the web app's reader (ifc.js) on the same files.
use es_core::ifc;
use serde_json::Value;

fn close(a: f64, b: &Value, what: &str) {
    let b = b
        .as_f64()
        .unwrap_or_else(|| panic!("{what}: expected a number, got {b}"));
    assert!(
        (a - b).abs() <= 1e-9 * (1.0 + b.abs()),
        "{what}: {a} vs {b}"
    );
}
fn pts(a: &[[f64; 2]], b: &Value, what: &str) {
    let b = b.as_array().unwrap();
    assert_eq!(a.len(), b.len(), "{what}: point count");
    for (k, p) in a.iter().enumerate() {
        close(p[0], &b[k][0], what);
        close(p[1], &b[k][1], what);
    }
}
fn opt(a: Option<f64>, b: &Value, what: &str) {
    match a {
        Some(x) => close(x, b, what),
        None => assert!(b.is_null(), "{what}: expected {b}"),
    }
}
fn check(name: &str) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    // a Revit export of someone else's model is checked when present, but is not kept in the repository
    if !std::path::Path::new(&format!("{dir}{name}.ifc")).exists() {
        eprintln!("{name}.ifc not present; skipped");
        return;
    }
    let bytes = std::fs::read(format!("{dir}{name}.ifc")).unwrap();
    let text: String = bytes.iter().map(|&b| b as char).collect(); // latin-1, as the expected values were made
    let e: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{dir}{name}_expected.json")).unwrap(),
    )
    .unwrap();
    let d = ifc::read(&text).unwrap();
    assert_eq!(
        d.entities as u64,
        e["entities"].as_u64().unwrap(),
        "entities"
    );
    close(d.unit, &e["unit"], "unit");
    assert_eq!(d.unit_name, e["unitName"].as_str().unwrap());
    assert_eq!(d.schema, e["schema"].as_str().unwrap());
    assert_eq!(d.lifts as u64, e["lifts"].as_u64().unwrap(), "lifts");
    let w: Vec<&str> = e["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    assert_eq!(d.warnings, w, "warnings");
    let arr = |k: &str| e[k].as_array().unwrap().clone();
    assert_eq!(d.storeys.len(), arr("storeys").len(), "storeys");
    for (s, x) in d.storeys.iter().zip(arr("storeys")) {
        assert_eq!(s.name, x["name"].as_str().unwrap());
        close(s.z, &x["z"], "storey z");
        close(s.zw, &x["zw"], "storey zw");
    }
    assert_eq!(d.spaces.len(), arr("spaces").len(), "spaces");
    for (s, x) in d.spaces.iter().zip(arr("spaces")) {
        assert_eq!(s.name, x["name"].as_str().unwrap());
        assert_eq!(
            s.storey as u64,
            x["storey"].as_u64().unwrap(),
            "space storey {}",
            s.name
        );
        pts(&s.pts, &x["pts"], &s.name);
    }
    assert_eq!(d.doors.len(), arr("doors").len(), "doors");
    for (s, x) in d.doors.iter().zip(arr("doors")) {
        assert_eq!(s.name, x["name"].as_str().unwrap());
        assert_eq!(
            s.storey as u64,
            x["storey"].as_u64().unwrap(),
            "door storey {}",
            s.name
        );
        pts(
            &[s.a, s.b],
            &Value::Array(vec![x["a"].clone(), x["b"].clone()]),
            &s.name,
        );
        close(s.thick, &x["thick"], "door thick");
        close(s.width, &x["width"], "door width");
    }
    assert_eq!(d.stairs.len(), arr("stairs").len(), "stairs");
    for (s, x) in d.stairs.iter().zip(arr("stairs")) {
        assert_eq!(s.name, x["name"].as_str().unwrap());
        assert_eq!(
            (s.from as u64, s.to as u64),
            (x["from"].as_u64().unwrap(), x["to"].as_u64().unwrap()),
            "stair storeys"
        );
        pts(
            &[s.a, s.b],
            &Value::Array(vec![x["a"].clone(), x["b"].clone()]),
            &s.name,
        );
        close(s.width, &x["width"], "stair width");
        opt(s.riser, &x["riser"], "riser");
        opt(s.tread, &x["tread"], "tread");
        assert_eq!(s.flights as u64, x["flights"].as_u64().unwrap(), "flights");
        close(s.speed_mod, &x["speedMod"], "speedMod");
    }
    assert_eq!(d.walls.len(), arr("walls").len(), "walls");
    for (k, (s, x)) in d.walls.iter().zip(arr("walls")).enumerate() {
        assert_eq!(
            s.storey as u64,
            x["storey"].as_u64().unwrap(),
            "wall {k} storey"
        );
        assert_eq!(s.column, x["column"].as_bool().unwrap(), "wall {k} kind");
        pts(&s.pts, &x["pts"], &format!("wall {k}"));
    }
}
#[test]
fn revit_export_matches_the_web_reader() {
    check("revit2019-small");
}
#[test]
fn test_building_matches_the_web_reader() {
    check("test-building");
}
#[test]
fn not_an_ifc_file_is_refused() {
    assert!(ifc::read("hello").is_err());
}

/// The project built from an IFC file is the one the web app builds (dumped from the web app in a browser).
fn check_model(name: &str) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    // a Revit export of someone else's model is checked when present, but is not kept in the repository
    if !std::path::Path::new(&format!("{dir}{name}.ifc")).exists() {
        eprintln!("{name}.ifc not present; skipped");
        return;
    }
    let bytes = std::fs::read(format!("{dir}{name}.ifc")).unwrap();
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let e: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}{name}_model.json")).unwrap())
            .unwrap();
    let d = ifc::read(&text).unwrap();
    let m = ifc::build(
        &d,
        &format!("{name}.ifc"),
        e["code"].as_str().unwrap(),
        e["profile"].as_str().unwrap(),
        0.175,
        0.25,
    );
    let fi = |id: &str| m.floors.iter().position(|f| f.id == id).unwrap() as u64;
    let arr = |k: &str| e[k].as_array().unwrap().clone();
    assert_eq!(m.floors.len(), arr("floors").len());
    for (f, x) in m.floors.iter().zip(arr("floors")) {
        assert_eq!(f.name, x["name"].as_str().unwrap());
        close(f.z, &x["z"], "floor z");
        close(f.h, &x["h"], "floor h");
        let dr = f
            .extra
            .get("drawings")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let xd = x["drawings"].as_array().unwrap();
        assert_eq!(dr.len(), xd.len(), "drawings on {}", f.name);
        for (a, b) in dr.iter().zip(xd) {
            assert_eq!(a["name"], b["name"]);
            assert_eq!(a["unitName"], b["unitName"]);
            let (pa, pb) = (
                a["paths"].as_array().unwrap(),
                b["paths"].as_array().unwrap(),
            );
            assert_eq!(pa.len(), pb.len(), "wall count on {}", f.name);
            for (u, v) in pa.iter().zip(pb) {
                assert_eq!((&u["layer"], &u["closed"]), (&v["layer"], &v["closed"]));
                let q: Vec<[f64; 2]> = serde_json::from_value(u["pts"].clone()).unwrap();
                pts(&q, &v["pts"], "wall path");
            }
        }
    }
    assert_eq!(m.rooms.len(), arr("rooms").len(), "rooms");
    for (r, x) in m.rooms.iter().zip(arr("rooms")) {
        assert_eq!(r.name, x["name"].as_str().unwrap());
        assert_eq!(r.usage, x["usage"].as_str().unwrap(), "use of {}", r.name);
        close(r.factor, &x["factor"], "factor");
        assert_eq!(fi(&r.floor), x["floor"].as_u64().unwrap());
        pts(&r.pts, &x["pts"], &r.name);
    }
    assert_eq!(m.doors.len(), arr("doors").len(), "doors");
    for (r, x) in m.doors.iter().zip(arr("doors")) {
        assert_eq!(fi(&r.floor), x["floor"].as_u64().unwrap());
        pts(
            &[r.a, r.b],
            &Value::Array(vec![x["a"].clone(), x["b"].clone()]),
            "door",
        );
    }
    assert_eq!(m.exits.len(), arr("exits").len(), "exits");
    for (r, x) in m.exits.iter().zip(arr("exits")) {
        assert_eq!(r.name, x["name"].as_str().unwrap());
        assert_eq!(fi(&r.floor), x["floor"].as_u64().unwrap());
        pts(
            &[r.a, r.b],
            &Value::Array(vec![x["a"].clone(), x["b"].clone()]),
            "exit",
        );
    }
    assert_eq!(m.links.len(), arr("links").len(), "stairs");
    for (l, x) in m.links.iter().zip(arr("links")) {
        assert_eq!(l.name, x["name"].as_str().unwrap());
        assert_eq!(
            (fi(&l.floor_a), fi(&l.floor_b)),
            (x["floorA"].as_u64().unwrap(), x["floorB"].as_u64().unwrap())
        );
        pts(
            &[l.a, l.b],
            &Value::Array(vec![x["a"].clone(), x["b"].clone()]),
            "stair",
        );
        close(l.width, &x["width"], "stair width");
        close(l.riser, &x["riser"], "riser");
        close(l.tread, &x["tread"], "tread");
        close(l.speed_mod, &x["speedMod"], "speedMod");
        assert_eq!(l.extra["fromIfc"], x["fromIfc"]);
    }
}
#[test]
fn revit_export_builds_the_same_project() {
    check_model("revit2019-small");
}
#[test]
fn test_building_builds_the_same_project() {
    check_model("test-building");
}
#[test]
fn room_names_suggest_uses_from_the_code_table() {
    assert_eq!(
        ifc::guess_use("110 Corridor", "NCC").0,
        "Circulation only (no occupants)"
    );
    assert_eq!(
        ifc::guess_use("Room 12", "IBC").0,
        ifc::guess_use("Apartment", "IBC").0
    );
    assert_eq!(ifc::guess_use("Zzz", "IBC").0, "Business area");
}

/* ---- damaged files: the reader answers, it does not hang or stop the program ---- */

/// The test model with one more line at the end of its data.
fn damaged(line: &str) -> String {
    let text = include_str!("data/test-building.ifc");
    let k = text.rfind("ENDSEC;").unwrap();
    format!("{}{line}\n{}", &text[..k], &text[k..])
}
/// Read on another thread, so a reader that never answers fails the test and does not stall it.
fn read_in_time(text: String) -> Result<ifc::IfcData, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ifc::read(&text));
    });
    rx.recv_timeout(std::time::Duration::from_secs(20))
        .expect("the IFC reader gave no answer in 20 s")
}
/// #654 is the stair and #660 a flight in the test model. The flight's parent becomes #900001, which holds and is
/// held by #900002.
#[test]
fn a_loop_above_a_stair_flight_ends() {
    let d = read_in_time(damaged(
        "#900001=IFCBUILDINGELEMENTPROXY('a',$,'A',$,$,$,$,$,$);\n\
         #900002=IFCBUILDINGELEMENTPROXY('b',$,'B',$,$,$,$,$,$);\n\
         #900003=IFCRELAGGREGATES('c',$,$,$,#900001,(#660,#900002));\n\
         #900004=IFCRELAGGREGATES('d',$,$,$,#900002,(#900001));",
    ))
    .unwrap();
    // the rest of the model is still read
    assert!(!d.stairs.is_empty());
    assert_eq!(
        d.spaces.len(),
        ifc::read(&damaged("")).unwrap().spaces.len()
    );
}
#[test]
fn a_curve_made_of_itself_ends() {
    let mut t = damaged("#900001=IFCTRIMMEDCURVE(#900001,$,$,.T.,.PARAMETER.);");
    // every room outline in the model now points at the endless curve
    let from = "IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#";
    assert!(t.contains(from), "the test model has no free outlines");
    while let Some(k) = t.find(from) {
        let a = k + from.len();
        let b = a + t[a..].find(')').unwrap();
        t.replace_range(k..b, "IFCARBITRARYCLOSEDPROFILEDEF(.AREA., $,#900001");
    }
    read_in_time(t).unwrap();
}
#[test]
fn lists_nested_without_end_are_refused() {
    let deep = |n: usize| {
        damaged(&format!(
            "#900001=IFCPROXY({}1{});",
            "(".repeat(n),
            ")".repeat(n)
        ))
    };
    assert!(read_in_time(deep(100)).is_ok());
    for n in [1_000, 20_000, 200_000] {
        let e = read_in_time(deep(n)).err().expect("refused");
        assert!(e.contains("not a valid IFC file"), "{e}");
    }
    // a typed value opens a list too
    let e = read_in_time(damaged(&format!(
        "#900001=IFCPROXY({}",
        "IFCLABEL(".repeat(20_000)
    )));
    assert!(e.is_err());
}
#[test]
fn entity_numbers_too_long_to_hold_are_refused() {
    let long = "9".repeat(26);
    for line in [
        format!("#{long}=IFCPROXY('a');"),
        format!("#900001=IFCRELAGGREGATES('a',$,$,$,#1,(#{long}));"),
    ] {
        let e = read_in_time(damaged(&line)).err().expect("refused");
        assert!(e.contains("too long"), "{e}");
    }
    // the longest number that fits is still read
    assert!(read_in_time(damaged(&format!("#{}=IFCPROXY('a');", usize::MAX))).is_ok());
}
