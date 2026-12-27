//! Route network: the openings of the building (doors, exits, stair and ramp ends) joined through the
//! rooms they open onto. Inside a room the walk between two openings is the straight line between their
//! middle points (walls and furniture inside a room are not seen: a hand-calculation simplification).

use es_core::{geom, loads, sfpe, Model, Pt};

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Door,
    Exit,
    /// Bottom (`top == false`) or top end of a stair or ramp.
    LinkEnd {
        link: usize,
        top: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub name: String,
    pub floor: usize,
    pub at: Pt,
    /// Clear width as drawn, m.
    pub width: f64,
    /// Rooms this opening touches (one for an exit or a stair end, two for a door).
    pub rooms: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub to: usize,
    /// Distance walked, m (along the slope for a stair).
    pub length: f64,
    /// Walking speed on this leg as a fraction of level speed.
    pub frac: f64,
    /// Index of the stair or ramp ridden on this leg, if any.
    pub link: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct RoomInfo {
    pub floor: usize,
    pub centre: Pt,
    pub load: u32,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Network {
    pub nodes: Vec<Node>,
    pub adj: Vec<Vec<Edge>>,
    pub rooms: Vec<RoomInfo>,
    /// Openings of each room.
    pub room_nodes: Vec<Vec<usize>>,
    pub warnings: Vec<String>,
}

/// Which room of `floor` contains the point (the smallest one, so a room drawn inside another wins).
fn room_at(m: &Model, floor: usize, p: Pt) -> Option<usize> {
    let fid = &m.floors[floor].id;
    let mut best: Option<(usize, f64)> = None;
    for (i, r) in m.rooms.iter().enumerate() {
        if &r.floor != fid || !geom::point_in_poly(p[0], p[1], &r.pts) {
            continue;
        }
        let a = geom::area(&r.pts);
        if best.map_or(true, |(_, b)| a < b) {
            best = Some((i, a));
        }
    }
    best.map(|(i, _)| i)
}

/// Rooms on either side of an opening a–b (probed 0.2 m each side of its middle).
fn rooms_beside(m: &Model, floor: usize, a: Pt, b: Pt) -> Vec<usize> {
    let l = geom::len(a, b).max(1e-6);
    let (nx, ny) = (-(b[1] - a[1]) / l * 0.2, (b[0] - a[0]) / l * 0.2);
    let c = geom::mid(a, b);
    let mut out = vec![];
    for p in [[c[0] + nx, c[1] + ny], [c[0] - nx, c[1] - ny]] {
        if let Some(r) = room_at(m, floor, p) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

pub fn build(m: &Model) -> Network {
    let mut n = Network::default();
    let fi = |id: &str| m.floor_index(id).unwrap_or(0);
    for r in &m.rooms {
        n.rooms.push(RoomInfo {
            floor: fi(&r.floor),
            centre: geom::centroid(&r.pts),
            load: loads::room_load(r),
            name: r.name.clone(),
        });
    }
    n.room_nodes = vec![vec![]; m.rooms.len()];
    let add = |n: &mut Network, node: Node| {
        let k = n.nodes.len();
        for &r in &node.rooms {
            n.room_nodes[r].push(k);
        }
        n.nodes.push(node);
        n.adj.push(vec![]);
        k
    };
    for (i, d) in m.doors.iter().enumerate() {
        let f = fi(&d.floor);
        let rooms = rooms_beside(m, f, d.a, d.b);
        if rooms.len() < 2 {
            n.warnings.push(format!(
                "Door {} on {} does not join two rooms.",
                i + 1,
                m.floors[f].name
            ));
        }
        add(
            &mut n,
            Node {
                kind: NodeKind::Door,
                name: format!("Door {}", i + 1),
                floor: f,
                at: geom::mid(d.a, d.b),
                width: geom::len(d.a, d.b),
                rooms,
            },
        );
    }
    for e in &m.exits {
        let f = fi(&e.floor);
        let rooms = rooms_beside(m, f, e.a, e.b);
        if rooms.is_empty() {
            n.warnings
                .push(format!("Exit {} is not on the edge of a room.", e.name));
        }
        add(
            &mut n,
            Node {
                kind: NodeKind::Exit,
                name: e.name.clone(),
                floor: f,
                at: geom::mid(e.a, e.b),
                width: geom::len(e.a, e.b),
                rooms,
            },
        );
    }
    for (li, l) in m.links.iter().enumerate() {
        let (fa, fb) = (fi(&l.floor_a), fi(&l.floor_b));
        let run = geom::len(l.a, l.b).max(0.01);
        let u = [(l.b[0] - l.a[0]) / run, (l.b[1] - l.a[1]) / run];
        // the landing just beyond each end
        let pa = [l.a[0] - u[0] * 0.2, l.a[1] - u[1] * 0.2];
        let pb = [l.b[0] + u[0] * 0.2, l.b[1] + u[1] * 0.2];
        let ra: Vec<usize> = room_at(m, fa, pa).into_iter().collect();
        let rb: Vec<usize> = room_at(m, fb, pb).into_iter().collect();
        if ra.is_empty() || rb.is_empty() {
            n.warnings.push(format!(
                "{} does not reach a room at its {}.",
                l.name,
                if ra.is_empty() { "foot" } else { "head" }
            ));
        }
        let bot = add(
            &mut n,
            Node {
                kind: NodeKind::LinkEnd {
                    link: li,
                    top: false,
                },
                name: format!("{} (foot)", l.name),
                floor: fa,
                at: l.a,
                width: l.width,
                rooms: ra,
            },
        );
        let top = add(
            &mut n,
            Node {
                kind: NodeKind::LinkEnd {
                    link: li,
                    top: true,
                },
                name: format!("{} (head)", l.name),
                floor: fb,
                at: l.b,
                width: l.width,
                rooms: rb,
            },
        );
        let rise = m.floor_z(&l.floor_b) - m.floor_z(&l.floor_a);
        let length = run.hypot(rise);
        let frac = sfpe::terrain_fraction(&l.kind, l.riser, l.tread)
            * if l.speed_mod > 0.0 { l.speed_mod } else { 1.0 };
        if l.oneway <= 0 {
            n.adj[top].push(Edge {
                to: bot,
                length,
                frac,
                link: Some(li),
            });
        }
        if l.oneway >= 0 {
            n.adj[bot].push(Edge {
                to: top,
                length,
                frac,
                link: Some(li),
            });
        }
    }
    // walking across a room between its openings
    for r in 0..m.rooms.len() {
        let ns = n.room_nodes[r].clone();
        for &p in &ns {
            for &q in &ns {
                if p != q {
                    let length = geom::len(n.nodes[p].at, n.nodes[q].at);
                    n.adj[p].push(Edge {
                        to: q,
                        length,
                        frac: 1.0,
                        link: None,
                    });
                }
            }
        }
    }
    for (r, info) in n.rooms.iter().enumerate() {
        if info.load > 0 && n.room_nodes[r].is_empty() {
            n.warnings.push(format!(
                "{} ({} people) has no door, exit or stair.",
                info.name, info.load
            ));
        }
    }
    n
}

/// Shortest walking time (at speed 1 m/s, so seconds = metres / fraction) from every node to any exit,
/// and the next node on that route.
pub fn routes(n: &Network) -> (Vec<f64>, Vec<Option<usize>>) {
    routes_to(n, |i| n.nodes[i].kind == NodeKind::Exit)
}

/// As [`routes`], to the nodes `goal` picks.
pub fn routes_to(n: &Network, goal: impl Fn(usize) -> bool) -> (Vec<f64>, Vec<Option<usize>>) {
    let k = n.nodes.len();
    let mut dist = vec![f64::INFINITY; k];
    let mut next = vec![None; k];
    // reverse adjacency
    let mut radj: Vec<Vec<(usize, f64)>> = vec![vec![]; k];
    for (p, es) in n.adj.iter().enumerate() {
        for e in es {
            radj[e.to].push((p, e.length / e.frac.max(0.01)));
        }
    }
    let mut heap = std::collections::BinaryHeap::new();
    for (i, d) in dist.iter_mut().enumerate() {
        if goal(i) {
            *d = 0.0;
            heap.push(std::cmp::Reverse((Ord64(0.0), i)));
        }
    }
    while let Some(std::cmp::Reverse((Ord64(d), v))) = heap.pop() {
        if d > dist[v] {
            continue;
        }
        for &(u, c) in &radj[v] {
            let nd = d + c;
            if nd < dist[u] {
                dist[u] = nd;
                next[u] = Some(v);
                heap.push(std::cmp::Reverse((Ord64(nd), u)));
            }
        }
    }
    (dist, next)
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
struct Ord64(f64);
impl Eq for Ord64 {}
impl Ord for Ord64 {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0
            .partial_cmp(&o.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}
