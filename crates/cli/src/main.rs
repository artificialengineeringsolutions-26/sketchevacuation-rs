//! sketchevacuation-cli <project.json> [--engine hydraulic|sfpe|steering|auto] [--json]
use es_core::Model;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.iter().find(|a| {
        !a.starts_with("--") && !["hydraulic", "sfpe", "steering", "auto"].contains(&a.as_str())
    }) else {
        eprintln!("usage: sketchevacuation-cli <project.json> [--engine hydraulic|sfpe|steering|auto] [--json]");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("cannot read {path}: {e}");
        std::process::exit(1)
    });
    let mut m = Model::from_json(&text).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let engine = args
        .windows(2)
        .find(|w| w[0] == "--engine")
        .map(|w| w[1].as_str())
        .unwrap_or("auto");
    let json = args.iter().any(|a| a == "--json");
    if engine == "hydraulic" {
        let r = es_engines::hydraulic::run(&m);
        if json {
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
            return;
        }
        println!(
            "{} people, {:.0} out, last out {:.1} s (walk only {:.1} s)",
            r.people, r.out, r.time, r.walk_time
        );
        if let Some(c) = r.caution {
            println!("{c}");
        }
        for o in r
            .openings
            .iter()
            .filter(|o| o.max_queue > 0.5 || o.name.contains("xit"))
        {
            println!(
                "  {:<40} {:>5.2} m {:>6.2} p/s {:>7.0} people  last {:>7.1} s  queue {:>6.0}",
                o.name, o.width, o.capacity, o.people, o.last, o.max_queue
            );
        }
        for w in &r.warnings {
            println!("warning: {w}");
        }
        return;
    }
    if engine == "sfpe" || engine == "steering" {
        m.params.mode = engine.into();
    }
    let max_t = args
        .windows(2)
        .find(|w| w[0] == "--max")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(2000.0);
    let t0 = std::time::Instant::now();
    // a stadium starts with everyone at a seat where that can be done, as in the app
    match es_engines::seated::run(&m, max_t).map(|r| r.0) {
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
        Ok(sim) => {
            let s = sim.summary();
            let g = &sim.g;
            println!(
                "{{\"mode\":\"{}\",\"grid\":\"{}x{}x{}\",\"cell\":{},\"n\":{},\"out\":{},\"time\":{:.1},\"avg\":{:.1},\"maxTravel\":{:.1},\"climb\":{:.1},\"stalled\":{},\"cpu\":{:.2}}}",
                if g.sfpe { "sfpe" } else { "steering" },
                g.nx,
                g.ny,
                g.floors,
                (g.cell * 100.0).round() / 100.0,
                sim.n,
                s.out,
                s.time,
                s.avg_time,
                s.max_travel,
                s.max_climb,
                sim.stalled,
                t0.elapsed().as_secs_f64()
            );
            if let Some(c) = es_engines::seated::caution(&sim) {
                println!("   {c}");
            }
            if sim.has_ext {
                println!(
                    "   safe place {}  helped out {}  waiting for help {}{}",
                    s.parked,
                    s.assisted,
                    s.stuck,
                    s.fed_max
                        .map(|f| format!(
                            "  highest FED {f:.3}  FED>=0.3 {}  FED>=1 {}",
                            s.fed03, s.fed1
                        ))
                        .unwrap_or_default()
                );
            }
            for (k, q) in sim.queues.iter().enumerate() {
                println!(
                    "   queue {}: served {}  longest line {}  longest wait {:.1} s",
                    k + 1,
                    q.served,
                    q.peak,
                    q.wait_max
                );
            }
            let tu = sim.trigger_use();
            if !tu.is_empty() {
                println!("   triggers used by {tu:?}");
            }
            if sim.no_seat > 0 {
                println!("   people who found no free place {}", sim.no_seat);
            }
            for w in &sim.warnings {
                println!("   note: {w}");
            }
            println!(
                "   exits {}",
                g.exits
                    .iter()
                    .map(|e| format!("{}={}", e.name, e.count))
                    .collect::<Vec<_>>()
                    .join("  ")
            );
            if !g.links.is_empty() {
                println!(
                    "   links {}",
                    g.links
                        .iter()
                        .map(|l| format!(
                            "{}: up {} down {} peak {}",
                            l.name, l.count_up, l.count_down, l.peak
                        ))
                        .collect::<Vec<_>>()
                        .join("  |  ")
                );
            }
            if !g.lifts.is_empty() {
                println!(
                    "   lifts {}",
                    g.lifts
                        .iter()
                        .map(|e| format!("{}: carried {} trips {}", e.name, e.count, e.trips))
                        .collect::<Vec<_>>()
                        .join("  ")
                );
            }
            for w in &sim.warnings {
                println!("   warning: {w}");
            }
        }
    }
}
