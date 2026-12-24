//! Tools for the comparison with Pathfinder: run a case over several random starts and measure how people
//! leave (the discharge), so a gap in the total time can be traced to its cause before anything is changed.
//!
//! Only outputs are compared (exit times AES measured in its own Pathfinder runs). Nothing here is taken from
//! Pathfinder; the engine itself is untouched by this module.
use crate::agents;
use es_core::Model;
use serde_json::json;

/// When each person left, in order, for one run.
#[derive(Debug, Clone)]
pub struct Discharge {
    /// time of the last person out, s (the run's exit time)
    pub time: f64,
    /// exit times in rising order, s
    pub outs: Vec<f64>,
    pub total: usize,
}

impl Discharge {
    /// Seconds between the `k`-th person from the end and the last person. `tail(10)` is "the last ten out".
    pub fn tail(&self, k: usize) -> Option<f64> {
        let n = self.outs.len();
        (n > k).then(|| self.outs[n - 1] - self.outs[n - 1 - k])
    }
    /// Mean flow between the `from`-th and the `to`-th person out (counted from 1), people per second.
    pub fn flow_between(&self, from: usize, to: usize) -> Option<f64> {
        if from < 1 || to <= from || to > self.outs.len() {
            return None;
        }
        let dt = self.outs[to - 1] - self.outs[from - 1];
        (dt > 0.0).then(|| (to - from) as f64 / dt)
    }
    /// The longest wait between two people leaving one after the other, after the first `skip` people, s.
    pub fn longest_gap(&self, skip: usize) -> f64 {
        self.outs
            .windows(2)
            .skip(skip)
            .map(|w| w[1] - w[0])
            .fold(0.0, f64::max)
    }
}

/// Run the model's own engine with the given random seed (steps of 0.05 s, as the web app) and record when each
/// person leaves. The time recorded is the engine clock at the end of the step in which the person left.
pub fn discharge(m: &Model, seed: u32, max_t: f64) -> Result<Discharge, String> {
    let mut m = m.clone();
    m.params.extra.insert("seed".into(), json!(seed));
    let mut sim = agents::start(&m)?;
    let mut outs = Vec::with_capacity(sim.n);
    while !sim.done && sim.t < max_t {
        sim.step(0.05);
        while outs.len() < sim.out {
            outs.push(sim.t);
        }
    }
    let time = if sim.out < sim.n {
        f64::NAN
    } else {
        sim.summary().time
    };
    Ok(Discharge {
        time,
        outs,
        total: sim.n,
    })
}

pub fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}
/// Sample standard deviation (n − 1).
pub fn sd(v: &[f64]) -> f64 {
    if v.len() < 2 {
        return 0.0;
    }
    let m = mean(v);
    (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (v.len() - 1) as f64).sqrt()
}

/// SFPE hand figure for a single opening: people per second = specific flow × (clear width − 2 × boundary
/// layer). `flow` is the project's maximum specific flow (1.32 p/s/m by default, the SFPE maximum on the level,
/// see `es_core::sfpe::specific_flow`), `boundary` the project's boundary layer.
pub fn sfpe_door_flow(width: f64, boundary: f64, flow: f64) -> f64 {
    flow * (width - 2.0 * boundary).max(0.0)
}

/// Where a person is, measured from an opening: `along` is the distance along the opening's line from its
/// centre (negative towards end `a`), `off` the distance from that line.
pub fn from_opening(a: es_core::Pt, b: es_core::Pt, p: es_core::Pt) -> (f64, f64) {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let l = ux.hypot(uy);
    if l < 1e-9 {
        return (0.0, (p[0] - a[0]).hypot(p[1] - a[1]));
    }
    let (qx, qy) = (p[0] - a[0], p[1] - a[1]);
    (
        (qx * ux + qy * uy) / l - l / 2.0,
        (qx * uy - qy * ux).abs() / l,
    )
}

/// One of the last people inside, at the moment only `left` remained.
#[derive(Debug, Clone, Copy)]
pub struct TailPerson {
    /// along the opening's line from its centre, m
    pub along: f64,
    /// from the opening's line, m
    pub off: f64,
    /// speed over the step just taken, m/s
    pub speed: f64,
}

/// How people used one opening in one run: where each crossed it, and the state of the last people inside.
#[derive(Debug, Clone)]
pub struct OpeningTrace {
    pub discharge: Discharge,
    /// position along the opening (from its centre, m) where each person was last seen inside
    pub crossing: Vec<f64>,
    /// the people still inside when `left` remained
    pub tail: Vec<TailPerson>,
    pub width: f64,
}

impl OpeningTrace {
    /// Share of the tail standing beside the opening (outside its width, within `near` m of its line):
    /// people pressed against the wall next to the door rather than in front of it.
    pub fn beside(&self, near: f64) -> f64 {
        let n = self
            .tail
            .iter()
            .filter(|p| p.along.abs() > self.width / 2.0 && p.off < near)
            .count();
        n as f64 / self.tail.len().max(1) as f64
    }
    pub fn tail_speed(&self) -> f64 {
        mean(&self.tail.iter().map(|p| p.speed).collect::<Vec<_>>())
    }
    /// Count of crossings in `bins` equal bins across the opening (crossings outside it go to the end bins).
    pub fn crossing_bins(&self, bins: usize) -> Vec<usize> {
        let mut h = vec![0; bins];
        for c in &self.crossing {
            let f = (c / self.width + 0.5) * bins as f64;
            h[(f.floor().max(0.0) as usize).min(bins - 1)] += 1;
        }
        h
    }
}

/// As [`discharge`] (same seed, same 0.05 s steps, same times), and also traces one single-storey opening `a`-`b`.
/// It reads positions only; the run itself is the engine's own.
pub fn trace_opening(
    m: &Model,
    seed: u32,
    max_t: f64,
    a: es_core::Pt,
    b: es_core::Pt,
    left: usize,
) -> Result<OpeningTrace, String> {
    const DT: f64 = 0.05;
    let mut m = m.clone();
    m.params.extra.insert("seed".into(), json!(seed));
    let mut sim = agents::start(&m)?;
    let n = sim.n;
    let mut outs = Vec::with_capacity(n);
    let mut last = vec![[0.0f64; 2]; n];
    let mut tail = vec![];
    while !sim.done && sim.t < max_t {
        for (i, l) in last.iter_mut().enumerate() {
            if sim.st[i] != 2 {
                *l = [sim.x[i] as f64, sim.y[i] as f64];
            }
        }
        let before = sim.out;
        sim.step(DT);
        while outs.len() < sim.out {
            outs.push(sim.t);
        }
        if before + left < n && sim.out + left >= n {
            for (i, l) in last.iter().enumerate() {
                if sim.st[i] == 2 {
                    continue;
                }
                let p = [sim.x[i] as f64, sim.y[i] as f64];
                let (along, off) = from_opening(a, b, p);
                let speed = (p[0] - l[0]).hypot(p[1] - l[1]) / DT;
                tail.push(TailPerson { along, off, speed });
            }
        }
    }
    let time = if sim.out < n {
        f64::NAN
    } else {
        sim.summary().time
    };
    let crossing = last.iter().map(|&p| from_opening(a, b, p).0).collect();
    Ok(OpeningTrace {
        discharge: Discharge {
            time,
            outs,
            total: n,
        },
        crossing,
        tail,
        width: (b[0] - a[0]).hypot(b[1] - a[1]),
    })
}

/// The keep rule for a change to the engine (AES's rule for the Pathfinder match work): keep it only if the
/// mean gap over the cases falls and no case gets worse by more than 2 points. Gaps are in per cent of the
/// Pathfinder mean, each the mean of 10 runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub mean_before: f64,
    pub mean_after: f64,
    /// the case whose |gap| grew most, and by how many points
    pub worst: Option<(usize, f64)>,
    pub keep: bool,
}

pub fn judge(gap_before: &[f64], gap_after: &[f64]) -> Judgement {
    assert_eq!(
        gap_before.len(),
        gap_after.len(),
        "same cases before and after"
    );
    let mb = mean(&gap_before.iter().map(|g| g.abs()).collect::<Vec<_>>());
    let ma = mean(&gap_after.iter().map(|g| g.abs()).collect::<Vec<_>>());
    let worst = gap_before
        .iter()
        .zip(gap_after)
        .map(|(b, a)| a.abs() - b.abs())
        .enumerate()
        .max_by(|x, y| x.1.total_cmp(&y.1));
    let keep = ma < mb && worst.is_none_or(|(_, w)| w <= 2.0);
    Judgement {
        mean_before: mb,
        mean_after: ma,
        worst,
        keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discharge_measures() {
        let d = Discharge {
            time: 12.0,
            outs: (0..=12).map(|i| i as f64).collect(),
            total: 13,
        };
        assert_eq!(d.tail(10), Some(10.0));
        assert_eq!(d.tail(13), None);
        assert_eq!(d.flow_between(1, 11), Some(1.0));
        assert_eq!(d.flow_between(5, 5), None);
        assert_eq!(d.longest_gap(0), 1.0);
        assert!((sd(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]) - 2.138).abs() < 0.001);
        // 2.0 m opening, 0.15 m each side, 1.32 p/s/m: 1.32 x 1.7
        assert!((sfpe_door_flow(2.0, 0.15, 1.32) - 2.244).abs() < 1e-9);
    }

    #[test]
    fn opening_frame() {
        // a 2.0 m opening on the line x = 20, from y = 4.5 to 6.5
        let (a, b) = ([20.0, 4.5], [20.0, 6.5]);
        let (al, off) = from_opening(a, b, [19.7, 5.5]);
        assert!(al.abs() < 1e-12 && (off - 0.3).abs() < 1e-12);
        let (al, off) = from_opening(a, b, [19.8, 3.0]);
        assert!((al + 2.5).abs() < 1e-12 && (off - 0.2).abs() < 1e-12);
        let t = OpeningTrace {
            discharge: Discharge {
                time: 0.0,
                outs: vec![],
                total: 0,
            },
            crossing: vec![-1.2, -0.9, -0.1, 0.0, 0.4, 0.99],
            tail: vec![
                TailPerson {
                    along: -1.5,
                    off: 0.2,
                    speed: 0.1,
                }, // beside, against the wall
                TailPerson {
                    along: 0.3,
                    off: 0.5,
                    speed: 0.9,
                }, // in front
                TailPerson {
                    along: 1.6,
                    off: 1.4,
                    speed: 0.5,
                }, // to the side but well back
                TailPerson {
                    along: 1.2,
                    off: 0.6,
                    speed: 0.2,
                }, // beside
            ],
            width: 2.0,
        };
        assert_eq!(t.beside(1.0), 0.5);
        assert!((t.tail_speed() - 0.425).abs() < 1e-12);
        assert_eq!(t.crossing_bins(4), vec![2, 1, 2, 1]);
    }

    #[test]
    fn keep_rule() {
        // mean falls, no case worse: keep
        let j = judge(&[9.7, -0.2, 2.0], &[4.0, -0.5, 1.0]);
        assert!(j.keep, "{j:?}");
        // mean falls but one case 2.3 points worse: reject
        let j = judge(&[9.7, -0.2, 2.0], &[1.0, -2.5, 1.0]);
        assert!(!j.keep && j.worst.unwrap().0 == 1);
        // a sign change counts by size: -0.2 to +2.1 is 1.9 points worse, allowed
        assert!(judge(&[9.7, -0.2], &[5.0, 2.1]).keep);
        // mean does not fall: reject
        assert!(!judge(&[1.0, 1.0], &[1.0, 1.0]).keep);
    }
}
