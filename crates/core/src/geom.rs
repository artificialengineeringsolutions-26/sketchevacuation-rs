//! Plane geometry used by the engines and the app.
use crate::model::Pt;

pub fn len(a: Pt, b: Pt) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}
pub fn mid(a: Pt, b: Pt) -> Pt {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}
pub fn area(p: &[Pt]) -> f64 {
    let n = p.len();
    let mut s = 0.0;
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        s += a[0] * b[1] - b[0] * a[1];
    }
    s.abs() / 2.0
}
pub fn centroid(p: &[Pt]) -> Pt {
    let n = p.len();
    let (mut s, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        let f = a[0] * b[1] - b[0] * a[1];
        s += f;
        cx += (a[0] + b[0]) * f;
        cy += (a[1] + b[1]) * f;
    }
    if s.abs() < 1e-9 {
        let k = n.max(1) as f64;
        return [
            p.iter().map(|q| q[0]).sum::<f64>() / k,
            p.iter().map(|q| q[1]).sum::<f64>() / k,
        ];
    }
    [cx / (3.0 * s), cy / (3.0 * s)]
}
pub fn point_in_poly(x: f64, y: f64, p: &[Pt]) -> bool {
    let mut inside = false;
    let n = p.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let a = p[i];
        let b = p[j];
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
        j = i;
    }
    inside
}
/// Bounding box [x0, y0, x1, y1].
pub fn bounds(p: &[Pt]) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for q in p {
        b[0] = b[0].min(q[0]);
        b[1] = b[1].min(q[1]);
        b[2] = b[2].max(q[0]);
        b[3] = b[3].max(q[1]);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square() {
        let p = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]];
        assert!((area(&p) - 8.0).abs() < 1e-12);
        assert_eq!(centroid(&p), [2.0, 1.0]);
        assert!(point_in_poly(1.0, 1.0, &p));
        assert!(!point_in_poly(5.0, 1.0, &p));
    }
}
