//! Brings the model's small matte up to the size of the picture.
//!
//! Stretching alone blurs every edge by the scale factor. Around each pixel the matte is close to
//! a linear function of colour (the guided-filter model), so the detail the picture lost when it
//! was shrunk for the model says how the matte should change at full size. The result is kept
//! within what the model answered nearby, so texture inside the subject cannot open holes.

use image::RgbImage;
use rayon::prelude::*;

use crate::engine::Matte;
use crate::sample::{Taps, bilinear};

/// Window radius, in model pixels, over which the colour-to-opacity relation is fitted.
const RADIUS: usize = 1;
/// Keeps the fit calm where the colours barely vary (colours are 0..1).
const EPSILON: f64 = 1e-4;
/// Opacity below and above which a pixel is treated as fully clear or fully solid.
const FLOOR: f32 = 0.02;
const CEILING: f32 = 0.98;

fn settle(alpha: f32) -> f32 {
    ((alpha - FLOOR) / (CEILING - FLOOR)).clamp(0.0, 1.0)
}

/// Mean over a (2r+1)² window, shrinking at the borders.
fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut rows = vec![0f32; w * h];
    rows.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(out, row)| {
        let mut sum: f64 = row[..=r.min(w - 1)].iter().map(|&v| f64::from(v)).sum();
        for x in 0..w {
            let count = (x + r).min(w - 1) - x.saturating_sub(r) + 1;
            out[x] = (sum / count as f64) as f32;
            if x + r + 1 < w {
                sum += f64::from(row[x + r + 1]);
            }
            if x >= r {
                sum -= f64::from(row[x - r]);
            }
        }
    });
    let mut out = vec![0f32; w * h];
    let mut sums = vec![0f64; w];
    let add = |sums: &mut [f64], y: usize, sign: f64| {
        for (s, &v) in sums.iter_mut().zip(&rows[y * w..(y + 1) * w]) {
            *s += sign * f64::from(v);
        }
    };
    for y in 0..=r.min(h - 1) {
        add(&mut sums, y, 1.0);
    }
    for y in 0..h {
        let count = ((y + r).min(h - 1) - y.saturating_sub(r) + 1) as f64;
        for (o, s) in out[y * w..(y + 1) * w].iter_mut().zip(&sums) {
            *o = (s / count) as f32;
        }
        if y + r + 1 < h {
            add(&mut sums, y + r + 1, 1.0);
        }
        if y >= r {
            add(&mut sums, y - r, -1.0);
        }
    }
    out
}

/// Smallest and largest opacity in each pixel's 3×3 neighbourhood, interleaved.
fn local_range(alpha: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h * 2];
    out.par_chunks_mut(w * 2).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let (mut lo, mut hi) = (1f32, 0f32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let v = alpha[yy * w + xx];
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
            row[x * 2] = lo;
            row[x * 2 + 1] = hi;
        }
    });
    out
}

/// How much opacity changes per unit of red, green and blue around each pixel, interleaved.
fn slopes(m: &Matte) -> Vec<f32> {
    let (w, h, n) = (m.w, m.h, m.w * m.h);
    let plane = |f: &(dyn Fn(usize) -> f32 + Sync)| -> Vec<f32> {
        let raw: Vec<f32> = (0..n).into_par_iter().map(f).collect();
        box_blur(&raw, w, h, RADIUS)
    };
    let g = &m.guide;
    let p = &m.alpha;
    let mean_i: [Vec<f32>; 3] = std::array::from_fn(|c| plane(&|i| g[i * 3 + c]));
    let mean_p = plane(&|i| p[i]);
    let mean_ip: [Vec<f32>; 3] = std::array::from_fn(|c| plane(&|i| g[i * 3 + c] * p[i]));
    // rr, rg, rb, gg, gb, bb
    const PAIRS: [(usize, usize); 6] = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
    let mean_ii: [Vec<f32>; 6] = std::array::from_fn(|k| plane(&|i| g[i * 3 + PAIRS[k].0] * g[i * 3 + PAIRS[k].1]));

    let mut a = [vec![0f32; n], vec![0f32; n], vec![0f32; n]];
    let [ar, ag, ab] = &mut a;
    (ar.par_iter_mut(), ag.par_iter_mut(), ab.par_iter_mut()).into_par_iter().enumerate().for_each(|(i, (ar, ag, ab))| {
        let mi = [f64::from(mean_i[0][i]), f64::from(mean_i[1][i]), f64::from(mean_i[2][i])];
        let mp = f64::from(mean_p[i]);
        let cov: [f64; 3] = std::array::from_fn(|c| f64::from(mean_ip[c][i]) - mi[c] * mp);
        let var = |k: usize| f64::from(mean_ii[k][i]) - mi[PAIRS[k].0] * mi[PAIRS[k].1];
        let (rr, rg, rb, gg, gb, bb) = (var(0) + EPSILON, var(1), var(2), var(3) + EPSILON, var(4), var(5) + EPSILON);
        // Inverse of the symmetric 3×3 covariance by cofactors.
        let (irr, irg, irb) = (gg * bb - gb * gb, gb * rb - rg * bb, rg * gb - gg * rb);
        let (igg, igb, ibb) = (rr * bb - rb * rb, rb * rg - rr * gb, rr * gg - rg * rg);
        let det = rr * irr + rg * irg + rb * irb;
        if det > 1e-18 {
            *ar = ((irr * cov[0] + irg * cov[1] + irb * cov[2]) / det) as f32;
            *ag = ((irg * cov[0] + igg * cov[1] + igb * cov[2]) / det) as f32;
            *ab = ((irb * cov[0] + igb * cov[1] + ibb * cov[2]) / det) as f32;
        }
    });
    let a = a.map(|plane| box_blur(&plane, w, h, RADIUS));
    (0..n).flat_map(|i| [a[0][i], a[1][i], a[2][i]]).collect()
}

/// Opacity for every pixel of `rgb`, 0..1.
pub fn upscale(m: &Matte, rgb: &RgbImage, refine: bool) -> Vec<f32> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let (tx, ty) = (Taps::new(w, m.w), Taps::new(h, m.h));
    let mut out = vec![0f32; w * h];
    let pixels = rgb.as_raw();

    if !refine {
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let y = ty.at(y);
            for (x, v) in row.iter_mut().enumerate() {
                *v = settle(bilinear(&m.alpha, m.w, 1, 0, tx.at(x), y));
            }
        });
        return out;
    }

    let slope = slopes(m);
    let range = local_range(&m.alpha, m.w, m.h);
    out.par_chunks_mut(w).zip(pixels.par_chunks(w * 3)).enumerate().for_each(|(y, (row, px))| {
        let y = ty.at(y);
        for (x, v) in row.iter_mut().enumerate() {
            let t = tx.at(x);
            let base = bilinear(&m.alpha, m.w, 1, 0, t, y);
            let lo = bilinear(&range, m.w, 2, 0, t, y);
            let hi = bilinear(&range, m.w, 2, 1, t, y);
            let mut alpha = base;
            if hi - lo > 1e-3 {
                for c in 0..3 {
                    let lost = f32::from(px[x * 3 + c]) / 255.0 - bilinear(&m.guide, m.w, 3, c, t, y);
                    alpha += bilinear(&slope, m.w, 3, c, t, y) * lost;
                }
            }
            *v = settle(alpha.clamp(lo, hi));
        }
    });
    out
}
