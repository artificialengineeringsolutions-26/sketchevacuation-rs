//! SFPE relations, ported from the web app's engine.js (same constants, same formulas).
//! Sources as noted there: SFPE Handbook speed constant and density coefficient, the stair k table
//! by step slope (extended as Pathfinder does), specific flow clamped to densities 1.9–3.0 p/m².

pub const K_LEVEL: f64 = 1.4;
pub const A_SFPE: f64 = 0.266;
pub const D_FREE: f64 = 0.54;
pub const F_NORM: f64 = 1.0 - A_SFPE * D_FREE;

/// (riser/tread, k)
pub const K_TABLE: [(f64, f64); 6] = [
    (0.0, 1.4),
    (6.5 / 13.0, 1.23),
    (6.5 / 12.0, 1.16),
    (7.0 / 11.0, 1.08),
    (7.5 / 10.0, 1.00),
    (1.5, 0.034),
];

pub fn k_for_slope(slope: f64) -> f64 {
    let s = slope.max(0.0);
    for i in 1..K_TABLE.len() {
        if s <= K_TABLE[i].0 {
            let (s0, k0) = K_TABLE[i - 1];
            let (s1, k1) = K_TABLE[i];
            return k0 + (k1 - k0) * (s - s0) / (s1 - s0);
        }
    }
    K_TABLE[K_TABLE.len() - 1].1
}

/// Speed on a stair as a fraction of level speed (ramps and walkways: 1).
pub fn terrain_fraction(kind: &str, riser: f64, tread: f64) -> f64 {
    if kind == "ramp" || kind == "walkway" {
        return 1.0;
    }
    k_for_slope(riser / tread.max(0.01)) / K_LEVEL
}

/// Speed fraction at a room density D (p/m²), floored at `min_frac`.
pub fn density_fraction(d: f64, min_frac: f64) -> f64 {
    let f = (1.0 - A_SFPE * d) / F_NORM;
    f.clamp(min_frac, 1.0)
}

/// SFPE specific flow through an opening, p/s per metre of effective width.
pub fn specific_flow(d: f64, k: f64) -> f64 {
    let d = d.clamp(1.9, 3.0);
    k * d * (1.0 - A_SFPE * d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn values_match_the_web_engine() {
        // maximum specific flow on the level is the 1.32 p/s/m quoted by SFPE
        assert!((specific_flow(1.9, K_LEVEL) - 1.316).abs() < 0.001);
        // 7/11 stair
        assert!((k_for_slope(7.0 / 11.0) - 1.08).abs() < 1e-12);
        assert!((terrain_fraction("stair", 0.175, 0.25) - k_for_slope(0.7) / 1.4).abs() < 1e-12);
        assert_eq!(density_fraction(0.0, 0.15), 1.0);
    }
}
