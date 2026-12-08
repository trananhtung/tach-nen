//! Bilinear reading of a small plane at the positions of a larger one.

/// For each position of the large axis: the two small-axis indices and the weight of the second.
pub struct Taps(Vec<(u32, u32, f32)>);

impl Taps {
    pub fn new(large: usize, small: usize) -> Self {
        let scale = small as f32 / large as f32;
        Self(
            (0..large)
                .map(|i| {
                    let at = ((i as f32 + 0.5) * scale - 0.5).clamp(0.0, (small - 1) as f32);
                    let lo = at.floor() as usize;
                    (lo as u32, (lo + 1).min(small - 1) as u32, at - lo as f32)
                })
                .collect(),
        )
    }

    #[inline]
    pub fn at(&self, i: usize) -> (usize, usize, f32) {
        let (a, b, f) = self.0[i];
        (a as usize, b as usize, f)
    }
}

/// Value of channel `c` of an interleaved plane with `ch` channels and row length `w`.
#[inline]
pub fn bilinear(src: &[f32], w: usize, ch: usize, c: usize, x: (usize, usize, f32), y: (usize, usize, f32)) -> f32 {
    let at = |yy: usize, xx: usize| src[(yy * w + xx) * ch + c];
    let top = at(y.0, x.0) + (at(y.0, x.1) - at(y.0, x.0)) * x.2;
    let bottom = at(y.1, x.0) + (at(y.1, x.1) - at(y.1, x.0)) * x.2;
    top + (bottom - top) * y.2
}
