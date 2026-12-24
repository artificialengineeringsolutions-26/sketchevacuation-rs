//! The exit-width report gives the web app's figures on the sample building, before and after a run.
use es_core::Model;
use es_engines::{agents, exit_need};
use serde_json::Value;

#[test]
fn matches_the_web_report() {
    let e: Value = serde_json::from_str(include_str!("data/exit_need_web.json")).unwrap();
    let m = Model::from_json(&e["project"].to_string()).unwrap();
    let sim = agents::run(&m, 3000.0).unwrap();
    assert!((sim.summary().time - e["time"].as_f64().unwrap()).abs() < 0.05);
    let close = |a: f64, b: &Value, what: &str| {
        if b == "inf" {
            assert!(a.is_infinite(), "{what}");
        } else {
            let b = b.as_f64().unwrap();
            assert!((a - b).abs() < 1e-6 * (1.0 + b.abs()), "{what}: {a} vs {b}");
        }
    };
    for c in e["cases"].as_array().unwrap() {
        let t = c["v"].as_f64().unwrap() * if c["unit"] == "min" { 60.0 } else { 1.0 };
        let run = c["hasRun"].as_bool().unwrap();
        let r = exit_need::exit_need(
            &m,
            if run { Some(&sim) } else { None },
            t,
            c["discount"].as_bool().unwrap(),
        );
        assert_eq!(
            (r.n as u64, r.exits as u64, r.total as u64, r.discount),
            (
                c["N"].as_u64().unwrap(),
                c["exits"].as_u64().unwrap(),
                c["total"].as_u64().unwrap(),
                c["disc"].as_bool().unwrap()
            )
        );
        close(r.t, &c["T"], "T");
        close(r.flow, &c["flow"], "flow");
        close(r.bl, &c["bl"], "boundary");
        close(r.provided, &c["provided"], "provided");
        close(r.need_eff, &c["needEff"], "needed");
        let rows = c["rows"].as_array().unwrap();
        assert_eq!(r.rows.len(), rows.len(), "rows");
        for (q, x) in r.rows.iter().zip(rows) {
            assert_eq!(
                (q.kind, q.name.as_str()),
                (x["kind"].as_str().unwrap(), x["name"].as_str().unwrap())
            );
            close(q.w, &x["w"], "width");
            assert_eq!(
                q.n.map(|n| n as u64),
                x["n"].as_u64(),
                "people through {}",
                q.name
            );
            match q.last {
                Some(l) => assert!(
                    (l - x["last"].as_f64().unwrap()).abs() < 0.051,
                    "last through {}",
                    q.name
                ),
                None => assert!(x["last"].is_null()),
            }
            match q.need {
                // the first-arrival time comes from the run, so allow the run's own tolerance
                Some(nd) if nd.is_finite() => assert!(
                    (nd - x["need"].as_f64().unwrap()).abs() < 0.02 * nd.max(1.0),
                    "need {}: {nd} vs {}",
                    q.name,
                    x["need"]
                ),
                Some(_) => assert_eq!(x["need"], "inf"),
                None => assert!(x["need"].is_null()),
            }
        }
        assert!(exit_need::csv(&r).starts_with("SketchEvacuation: minimum exit width"));
    }
}
