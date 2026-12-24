//! How a flat thing looks from any side: the map between two planes that
//! keeps lines straight, through four points or the best through more.

pub struct Plane([f64; 8]);

impl Plane {
    /// The map that takes each first point to its second, by least squares.
    /// `None` if the points do not say one (three of them on a line).
    pub fn through(points: &[((f64, f64), (f64, f64))]) -> Option<Plane> {
        // u = (a x + b y + c) / (g x + h y + 1), v likewise with d, e, f:
        // two lines a point in the eight unknowns, as normal equations.
        let mut m = [[0f64; 9]; 8];
        let scale = points.iter().flat_map(|(p, q)| [p.0, p.1, q.0, q.1]).fold(1.0, |s: f64, v| s.max(v.abs()));
        for &((x, y), (u, v)) in points {
            let [x, y, u, v] = [x, y, u, v].map(|c| c / scale);
            for row in [[x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u], [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v]] {
                for i in 0..8 {
                    for j in 0..9 {
                        m[i][j] += row[i] * row[j];
                    }
                }
            }
        }
        for i in 0..8 {
            let pivot = (i..8).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
            m.swap(i, pivot);
            if m[i][i].abs() < 1e-18 {
                return None;
            }
            let line = m[i];
            for (k, other) in m.iter_mut().enumerate() {
                if k != i {
                    let factor = other[i] / line[i];
                    for (o, l) in other.iter_mut().zip(line) {
                        *o -= factor * l;
                    }
                }
            }
        }
        let [a, b, c, d, e, f, g, h] = std::array::from_fn(|i| m[i][8] / m[i][i]);
        Some(Plane([a, b, c * scale, d, e, f * scale, g / scale, h / scale]))
    }

    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f, g, h] = self.0;
        let below = g * x + h * y + 1.0;
        ((a * x + b * y + c) / below, (d * x + e * y + f) / below)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_points_and_more_give_the_map_back() {
        let true_map = Plane([1.2, 0.3, 40.0, -0.2, 0.9, 77.0, 0.0004, -0.0002]);
        let points: Vec<_> = [(0.0, 0.0), (97.0, 0.0), (0.0, 97.0), (97.0, 97.0), (30.0, 60.0), (60.0, 34.0)].map(|(x, y)| ((x, y), true_map.at(x, y))).into();
        for count in [4, 6] {
            let map = Plane::through(&points[..count]).unwrap();
            let (got, want) = (map.at(50.0, 20.0), true_map.at(50.0, 20.0));
            assert!((got.0 - want.0).abs() < 1e-4 && (got.1 - want.1).abs() < 1e-4, "{got:?} {want:?}");
        }
        assert!(Plane::through(&points[..3]).is_none());
    }
}
