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

/* ---- a file is read whole or not at all ---- */

const BUILDING: &str = include_str!("data/test-building.ifc");

/// Every place the file can stop, 95 per cent of it included: refused, and the message says it is incomplete.
/// Only the line end after the end marker can go.
#[test]
fn a_file_cut_short_anywhere_is_refused() {
    let whole = BUILDING.trim_end().len();
    assert!(ifc::read(&BUILDING[..whole]).is_ok());
    let first = "ISO-10303-21".len();
    // every byte near both ends and every 37th between them (a debug build is slow)
    let near = |k: &usize| *k < 1_500 || *k + 1_500 > whole || k % 37 == 0;
    for k in (0..whole).filter(near) {
        let e = ifc::read(&BUILDING[..k]).err();
        let e = e.unwrap_or_else(|| panic!("cut at byte {k} of {whole} and still read"));
        if k >= first {
            assert!(e.contains("incomplete"), "cut at {k}: {e}");
            assert!(
                e.contains("END-ISO-10303-21;") && e.contains("missing"),
                "{e}"
            );
        }
        assert!(e.contains("Nothing was loaded") || k < first, "{e}");
    }
}
#[test]
fn the_message_says_where_the_file_stops_and_what_is_missing() {
    // in the middle of an entity: 95 per cent of the file
    let e = ifc::read(&BUILDING[..BUILDING.len() * 95 / 100])
        .err()
        .unwrap();
    assert!(e.contains("stops in the middle of entity #"), "{e}");
    assert!(e.contains("(used by #"), "{e}");
    // in the middle of an entity's text, and of its number
    let k = BUILDING.find("AES test building").unwrap() + 5;
    let e = ifc::read(&BUILDING[..k]).err().unwrap();
    assert!(e.contains("middle of entity #1 (line 8)"), "{e}");
    let k = BUILDING.find("#654=").unwrap() + 3;
    let e = ifc::read(&BUILDING[..k]).err().unwrap();
    assert!(e.contains("middle of an entity"), "{e}");
    // between two entities
    let k = BUILDING.find("#654=").unwrap();
    let e = ifc::read(&BUILDING[..k]).err().unwrap();
    assert!(e.contains("after entity #653"), "{e}");
    // in the header
    let e = ifc::read(&BUILDING[..100]).err().unwrap();
    assert!(e.contains("stops before its building data"), "{e}");
    // everything but the end marker
    let k = BUILDING.find("END-ISO").unwrap();
    let e = ifc::read(&BUILDING[..k]).err().unwrap();
    assert!(e.contains("The end marker") && !e.contains("ENDSEC"), "{e}");
}
/// A piece lost from the middle leaves a proper end, so it is the references and the brackets that show it.
#[test]
fn a_file_with_a_piece_missing_is_refused() {
    let line = |id: &str| {
        let a = BUILDING.find(&format!("\n{id}=")).unwrap() + 1;
        (a, a + BUILDING[a..].find('\n').unwrap() + 1)
    };
    let (a, b) = line("#659");
    let e = ifc::read(&format!("{}{}", &BUILDING[..a], &BUILDING[b..]))
        .err()
        .unwrap();
    assert!(
        e.contains("incomplete") && e.contains("1 entity it uses is not in it: #659 (used by #"),
        "{e}"
    );
    // the end of one entity and the start of the next
    let (_, b) = line("#300");
    let e = ifc::read(&format!("{}{}", &BUILDING[..b - 6], &BUILDING[b + 3..]))
        .err()
        .unwrap();
    assert!(e.contains("not a valid IFC file: at line"), "{e}");
    // an entity left open before a whole one
    let e = ifc::read(&damaged(
        "#900001=IFCPROXY('a',(1.,2.);\n#900002=IFCPROXY('b');",
    ))
    .err()
    .unwrap();
    assert!(e.contains("entity #900001 is not closed"), "{e}");
}
/// What the standard allows and some programs write: comments, line ends inside an entity, small letters, several
/// data sections, a combined entity, nothing after the end marker.
#[test]
fn proper_files_in_other_layouts_are_read() {
    let rooms = ifc::read(BUILDING).unwrap().spaces.len();
    for t in [
        BUILDING.replace('\n', "\r\n"),
        format!("\u{feff}{BUILDING}"),
        BUILDING.replace("#654=IFCSTAIR(", "/* a stair; #1 */ #654 = \n IfcStair ("),
        damaged("#900001=(IFCA(1.)IFCB('x;#3',#1));"),
        damaged("ENDSEC;\nDATA;\n#900001=IFCPROXY('END-ISO-10303-21;');"),
        damaged("#900001=IFCPROXY(.5,-1.E-05,+2,\"0AF\",.T.,IFCLABEL ('a'),());"),
        BUILDING.trim_end().to_string(),
    ] {
        assert_eq!(ifc::read(&t).unwrap().spaces.len(), rooms);
    }
}
#[test]
fn files_that_are_not_ifc_text_say_what_they_are() {
    let utf16: String = BUILDING.chars().flat_map(|c| [c, '\0']).collect();
    for (t, say) in [
        (format!("\u{fffd}\u{fffd}{utf16}"), "UTF-16"),
        (format!("\u{ff}\u{fe}{utf16}"), "UTF-16"),
        ("PK\u{3}\u{4}rest".into(), "zip"),
        ("<html>DATA;</html>".into(), "not an IFC file"),
        (String::new(), "not an IFC file"),
    ] {
        let e = ifc::read(&t).err().unwrap();
        assert!(e.contains(say), "{e}");
    }
}

/* ---- placements ---- */

/// `n` placements, each on the next, with the building's own storey placement #22 at the far end of the first one;
/// `last` is what the top one stands on.
fn chain(n: usize, last: &str) -> String {
    let mut s = String::new();
    for k in 0..n {
        let on = if k + 1 < n {
            format!("#{}", 900_001 + k)
        } else {
            last.to_string()
        };
        s += &format!("#{}=IFCLOCALPLACEMENT({on},#21);\n", 900_000 + k);
    }
    damaged(&s)
}
#[test]
fn long_placement_chains_are_refused_without_stopping_the_program() {
    // read_in_time runs the reader on a thread with the usual 2 MB stack
    assert!(read_in_time(chain(1_000, "$")).is_ok());
    for n in [1_001, 5_000, 100_000] {
        let e = read_in_time(chain(n, "$")).err().expect("refused");
        assert!(e.contains("more than 1000 placements"), "{n}: {e}");
    }
    // the order of the lines does not matter: the same chain, top first
    let t = chain(5_000, "$");
    let (a, b) = (t.find("#900000=").unwrap(), t.rfind("ENDSEC;").unwrap());
    let mut l: Vec<&str> = t[a..b].lines().collect();
    l.reverse();
    let e = read_in_time(format!("{}{}\n{}", &t[..a], l.join("\n"), &t[b..]));
    assert!(e.err().unwrap().contains("more than 1000 placements"));
}
#[test]
fn placements_in_a_loop_are_refused() {
    for n in [1, 2, 500] {
        let e = read_in_time(chain(n, "#900000")).err().expect("refused");
        assert!(e.contains(&format!("through {n} placement(s)")), "{e}");
    }
    assert!(read_in_time(chain(100_000, "#900000")).is_err());
    // the building's own: the ground storey stands on a room that stands on the storey
    let t = BUILDING.replace("#22=IFCLOCALPLACEMENT($,", "#22=IFCLOCALPLACEMENT(#35,");
    assert_ne!(t, BUILDING);
    let e = read_in_time(t).err().expect("refused");
    assert!(
        e.contains("stands on itself, through 2 placement(s)"),
        "{e}"
    );
}
/// A long chain inside the limit puts things where the sum of its links says.
#[test]
fn a_chain_within_the_limit_adds_up() {
    let mut s = String::from("#900000=IFCCARTESIANPOINT((1.,0.,0.));\n#900001=IFCAXIS2PLACEMENT3D(#900000,$,$);\n#900002=IFCLOCALPLACEMENT($,#21);\n");
    for k in 0..900 {
        s += &format!(
            "#{}=IFCLOCALPLACEMENT(#{},#900001);\n",
            900_003 + k,
            900_002 + k
        );
    }
    // the ground storey's placement #22 becomes the end of the chain: 900 mm further along the building
    let t = damaged(&s).replace(
        "#22=IFCLOCALPLACEMENT($,#21);",
        "#22=IFCLOCALPLACEMENT(#900902,#900903);\n#900903=IFCAXIS2PLACEMENT3D(#6,$,$);",
    );
    let (a, b) = (ifc::read(BUILDING).unwrap(), read_in_time(t).unwrap());
    let moved = |k: usize| {
        let (p, q) = (a.spaces[k].pts[0], b.spaces[k].pts[0]);
        (p[0] - q[0]).hypot(p[1] - q[1])
    };
    assert!((0..a.spaces.len()).any(|k| (moved(k) - 0.9).abs() < 1e-6));
}

/* ---- shapes and coordinates ---- */

/// The test model with every free room outline replaced by curve #900000.
fn outlined(lines: &str) -> String {
    let mut t = damaged(lines);
    let from = "IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#";
    while let Some(k) = t.find(from) {
        let b = k + t[k..].find(')').unwrap();
        t.replace_range(k..b, "IFCARBITRARYCLOSEDPROFILEDEF(.AREA., $,#900000");
    }
    t
}
#[test]
fn curves_that_double_at_every_level_or_nest_too_deep_are_refused() {
    let end = "#999999=IFCPOLYLINE((#6,#18,#6));";
    // each curve uses the next one twice, 40 levels deep
    let mut s = String::from(end);
    for k in 0..40 {
        let next = if k < 39 { 900_002 + 2 * k } else { 999_999 };
        s += &format!("\n#{}=IFCCOMPOSITECURVE((#{},#{}),.F.);\n#{}=IFCCOMPOSITECURVESEGMENT(.CONTINUOUS.,.T.,#{next});",
            900_000 + 2 * k, 900_001 + 2 * k, 900_001 + 2 * k, 900_001 + 2 * k);
    }
    let e = read_in_time(outlined(&s)).err().expect("refused");
    assert!(e.contains("points and pieces"), "{e}");
    // each curve is a trim of the next, 100,000 deep
    let mut s = String::from(end);
    for k in 0..99_000 {
        let next = if k < 98_999 { 900_001 + k } else { 999_999 };
        s += &format!(
            "\n#{}=IFCTRIMMEDCURVE(#{next},$,$,.T.,.PARAMETER.);",
            900_000 + k
        );
    }
    let e = read_in_time(outlined(&s)).err().expect("refused");
    assert!(e.contains("nested more than 50 deep"), "{e}");
}
#[test]
fn coordinates_no_building_has_are_refused() {
    // a corner of a room outline or of a wall; a value no number can hold; a value that is not a number
    let k = BUILDING.find("=IFCARBITRARYCLOSEDPROFILEDEF").unwrap();
    let a = k + BUILDING[k..].find(",$,#").unwrap() + 3;
    let curve = &BUILDING[a..a + BUILDING[a..].find(')').unwrap()];
    let c = BUILDING.find(&format!("\n{curve}=")).unwrap();
    let p = c + BUILDING[c..].find("((#").unwrap() + 2;
    let pt = &BUILDING[p..p + BUILDING[p..].find(',').unwrap()];
    let q = BUILDING.find(&format!("\n{pt}=")).unwrap() + 1;
    let e = q + BUILDING[q..].find('\n').unwrap();
    let with = |v: &str| {
        format!(
            "{}{pt}=IFCCARTESIANPOINT(({v},0.));{}",
            &BUILDING[..q],
            &BUILDING[e..]
        )
    };
    for v in ["-9.9E18", "1.E9"] {
        let e = ifc::read(&with(v)).err().expect(v);
        assert!(e.contains("km across"), "{v}: {e}");
    }
    for v in ["1.E400", "NaN", "12.3.4", "0,5x"] {
        let e = ifc::read(&with(v)).err().expect(v);
        assert!(e.contains(&format!("entity {pt} has")), "{v}: {e}");
    }
}
