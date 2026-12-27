//! SFPE hydraulic engine: the hand-calculation method run over the route network.
//!
//! Each room's people walk from the room centre to the nearest exit by the shortest route. They walk at the
//! reference speed (times the stair fraction on stairs) and queue at every opening, which passes at most
//! `Fsmax × effective width` people per second (effective width = clear width − 2 × boundary layer;
//! Fsmax = SFPE specific flow at the optimum density, k = 1.40 on the level, the stair k on a flight).
//! People are moved as a fluid in 0.25 s steps, first come first served at each opening.
//! What it leaves out, on purpose: slowing with crowd density while walking, room density limits, route
//! changes to avoid queues, walls inside a room. It also leaves out seats: where people start seated the time to
//! leave the rows is missing, and `Result::caution` says so. Use it to check the agent engines and to size widths.

use crate::network::{self, Network, NodeKind};
use es_core::{sfpe, Model};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct OpeningResult {
    pub name: String,
    pub floor: usize,
    pub width: f64,
    /// People per second it can pass.
    pub capacity: f64,
    pub people: f64,
    pub first: f64,
    pub last: f64,
    pub max_queue: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Result {
    pub engine: &'static str,
    pub people: u32,
    pub out: f64,
    /// Time the last person is through an exit, s.
    pub time: f64,
    /// Words that must stand beside `time` wherever it is shown or saved: people start seated and this method
    /// leaves the seats out.
    pub caution: Option<&'static str>,
    /// Time the last person would take with no queues (longest walk), s.
    pub walk_time: f64,
    pub openings: Vec<OpeningResult>,
    /// People out by time: (s, people).
    pub curve: Vec<(f64, f64)>,
    pub warnings: Vec<String>,
}

struct Packet {
    amount: f64,
    /// Route: node indices, the last one an exit.
    route: usize,
    step: usize,
    ready: f64,
}

pub fn run(m: &Model) -> Result {
    let net = network::build(m);
    run_on(m, &net)
}

pub fn run_on(m: &Model, net: &Network) -> Result {
    let p = &m.params;
    let speed = if p.ref_speed > 0.0 { p.ref_speed } else { 1.19 };
    let bl = p.boundary.max(0.0);
    let mut warnings = net.warnings.clone();
    let (dist, next) = network::routes(net);
    let k = net.nodes.len();

    // capacity of each opening, p/s
    let cap: Vec<f64> = net
        .nodes
        .iter()
        .map(|nd| {
            let we = (nd.width - 2.0 * bl).max(0.2);
            let kk = match nd.kind {
                NodeKind::LinkEnd { link, .. } => {
                    let l = &m.links[link];
                    sfpe::terrain_fraction(&l.kind, l.riser, l.tread) * sfpe::K_LEVEL
                }
                _ => sfpe::K_LEVEL,
            };
            // web-app door flow (params.flow, 1.32 by default) on the level; the stair k scales it on a flight
            p.flow.max(0.1) * (kk / sfpe::K_LEVEL) * we
        })
        .collect();

    // routes from each room: the room's best first opening, then follow `next`
    let mut routes: Vec<(Vec<usize>, Vec<f64>)> = vec![]; // nodes, time to walk to each node from the previous point
    let mut packets: Vec<Packet> = vec![];
    let mut people = 0u32;
    let mut walk_time: f64 = 0.0;
    for (r, info) in net.rooms.iter().enumerate() {
        if info.load == 0 {
            continue;
        }
        people += info.load;
        let first = net.room_nodes[r]
            .iter()
            .copied()
            .filter(|&q| dist[q].is_finite())
            .min_by(|&a, &b| {
                let da = es_core::geom::len(info.centre, net.nodes[a].at) + dist[a];
                let db = es_core::geom::len(info.centre, net.nodes[b].at) + dist[b];
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            });
        let Some(first) = first else {
            warnings.push(format!(
                "{} ({} people) has no route to an exit.",
                info.name, info.load
            ));
            continue;
        };
        let mut nodes = vec![first];
        let mut legs = vec![es_core::geom::len(info.centre, net.nodes[first].at) / speed];
        let mut cur = first;
        let mut guard = 0;
        while net.nodes[cur].kind != NodeKind::Exit && guard < k + 2 {
            let nx = next[cur].expect("finite distance has a next node");
            let e = net.adj[cur]
                .iter()
                .filter(|e| e.to == nx)
                .min_by(|a, b| {
                    (a.length / a.frac)
                        .partial_cmp(&(b.length / b.frac))
                        .unwrap()
                })
                .unwrap();
            legs.push(e.length / (speed * e.frac.max(0.01)));
            nodes.push(nx);
            cur = nx;
            guard += 1;
        }
        walk_time = walk_time.max(legs.iter().sum());
        let id = routes.len();
        packets.push(Packet {
            amount: info.load as f64,
            route: id,
            step: 0,
            ready: legs[0],
        });
        routes.push((nodes, legs));
    }

    let mut res: Vec<OpeningResult> = net
        .nodes
        .iter()
        .enumerate()
        .map(|(i, nd)| OpeningResult {
            name: nd.name.clone(),
            floor: nd.floor,
            width: nd.width,
            capacity: cap[i],
            people: 0.0,
            first: f64::NAN,
            last: 0.0,
            max_queue: 0.0,
        })
        .collect();
    let dt = 0.25;
    let total = packets.iter().map(|q| q.amount).sum::<f64>();
    let mut out = 0.0;
    let mut t = 0.0;
    let mut curve = vec![(0.0, 0.0)];
    let mut budget = vec![0.0f64; k];
    while out < total - 1e-6 && t < 36000.0 {
        t += dt;
        for (i, b) in budget.iter_mut().enumerate() {
            *b = cap[i] * dt;
        }
        // first come, first served: oldest ready first
        packets.sort_by(|a, b| {
            a.ready
                .partial_cmp(&b.ready)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut queue = vec![0.0f64; k];
        let mut moved: Vec<Packet> = vec![];
        for pk in packets.iter_mut() {
            if pk.amount <= 1e-9 || pk.ready > t {
                continue;
            }
            let (nodes, legs) = &routes[pk.route];
            let node = nodes[pk.step];
            let pass = pk.amount.min(budget[node]);
            if pass > 1e-9 {
                budget[node] -= pass;
                pk.amount -= pass;
                let o = &mut res[node];
                if o.first.is_nan() {
                    o.first = t;
                }
                o.last = t;
                o.people += pass;
                if pk.step + 1 >= nodes.len() {
                    out += pass;
                } else {
                    moved.push(Packet {
                        amount: pass,
                        route: pk.route,
                        step: pk.step + 1,
                        ready: t + legs[pk.step + 1],
                    });
                }
            }
            queue[node] += pk.amount;
        }
        for (i, q) in queue.iter().enumerate() {
            if *q > res[i].max_queue {
                res[i].max_queue = *q;
            }
        }
        packets.retain(|q| q.amount > 1e-9);
        packets.extend(moved);
        if (t / 5.0).fract() < 1e-9 || out >= total - 1e-6 {
            curve.push((t, out));
        }
    }
    if out < total - 1e-6 {
        warnings.push(format!(
            "{:.0} people had not left after 10 hours: check the routes.",
            total - out
        ));
    }
    let openings = res.into_iter().filter(|o| o.people > 0.0).collect();
    Result {
        engine: "hydraulic",
        people,
        out,
        time: if out > 0.0 { t } else { 0.0 },
        caution: crate::seated::hand_caution(m),
        walk_time,
        openings,
        curve,
        warnings,
    }
}
