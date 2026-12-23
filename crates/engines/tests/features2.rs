//! Waypoints, timed waits, changes of behaviour, profile and speed, queues, places, triggers and doors on a
//! timetable: the Rust engine must give the web app's results on the same projects (saved by the web app,
//! results from its engine, 23 December 2026).
use es_core::Model;
use es_engines::agents;
use serde_json::Value;

fn check(name: &str) {
    let dir = format!("{}/tests/data/features2", env!("CARGO_MANIFEST_DIR"));
    let exp: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/expected.json")).unwrap())
            .unwrap();
    let e = &exp[name];
    let m =
        Model::from_json(&std::fs::read_to_string(format!("{dir}/{name}.json")).unwrap()).unwrap();
    let s = agents::run(&m, 3000.0).unwrap();
    let r = s.summary();
    let f = |k: &str| e[k].as_f64().unwrap();
    let list = |k: &str| -> Vec<u32> {
        e[k].as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u32)
            .collect()
    };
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
    assert_eq!(
        s.stalled,
        e["stalled"].as_bool().unwrap(),
        "{name}: stopped early"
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
    let got: Vec<u32> = s.g.exits.iter().map(|o| o.count).collect();
    assert_eq!(got, list("exits"), "{name}: people per exit");
    let got: Vec<u32> = s.g.doors.iter().map(|o| o.count).collect();
    assert_eq!(got, list("doors"), "{name}: people per door");
    let got: Vec<u32> = s.g.lifts.iter().map(|o| o.count).collect();
    assert_eq!(got, list("lifts"), "{name}: people per lift");
    let got: Vec<u32> = s.queues.iter().map(|q| q.served).collect();
    assert_eq!(got, list("served"), "{name}: people served");
    let got: Vec<u32> = s.queues.iter().map(|q| q.peak as u32).collect();
    assert_eq!(got, list("peak"), "{name}: longest line");
    assert_eq!(s.trigger_use(), list("trig"), "{name}: trigger use");
    assert_eq!(
        s.no_seat,
        f("noSeat") as u32,
        "{name}: people without a place"
    );
    assert_eq!(
        s.seat_of.iter().filter(|&&v| v >= 0).count(),
        f("seats") as usize,
        "{name}: places held"
    );
    let sum: i64 = s
        .seat_of
        .iter()
        .filter(|&&v| v >= 0)
        .map(|&v| v as i64)
        .sum();
    assert_eq!(sum, f("seatSum") as i64, "{name}: which places are held");
    assert_eq!(
        s.hist_exits.len(),
        f("hist") as usize,
        "{name}: history samples"
    );
    let (d, rm, p) = s.history_csv(&[]);
    assert_eq!(
        d.lines().count(),
        s.hist_exits.len() + 2,
        "{name}: door history lines"
    );
    assert_eq!(
        rm.lines().count(),
        s.hist_rooms.len() + 2,
        "{name}: room history lines"
    );
    assert_eq!(
        p.lines().count(),
        r.total + 1,
        "{name}: one line per person"
    );
    let last: Vec<&str> = d.lines().last().unwrap().split(',').collect();
    let sum: u32 = (1..=s.g.exits.len())
        .map(|k| last[k].parse::<u32>().unwrap())
        .sum();
    assert_eq!(
        sum,
        s.g.exits.iter().map(|o| o.count).sum::<u32>(),
        "{name}: last history row equals the exit totals"
    );
}

macro_rules! case {
    ($($n:ident),*) => { $( #[test] fn $n() { check(stringify!($n)); } )* };
}
case!(
    steps_sfpe,
    steps_steering,
    queue_steering,
    queue_sfpe,
    seats_steering,
    seats_stay_sfpe,
    trigger_steering,
    trigger_behaviour_sfpe,
    doors_steering,
    doors_sfpe,
    combo_steering,
    staffdoor_steering,
    staffdoor_sfpe,
    lift_doors_steering,
    lift_doors_sfpe,
    place_priority_sfpe
);
