//! Removes the old background's colour from half-transparent pixels.
//!
//! An edge pixel shows `alpha·F + (1-alpha)·B`. Keeping that colour leaves a halo of the old
//! background on any new one, so the true foreground colour `F` is estimated with the multi-level
//! method of Germer et al., "Fast Multi-Level Foreground Estimation" (2020), on a reduced copy,
//! then corrected per pixel at full size so no detail is lost.

use image::{RgbImage, RgbaImage, imageops};
use rayon::prelude::*;

use crate::sample::{Taps, bilinear};

const REGULARIZATION: f32 = 1e-5;
const SMALL_SIZE: usize = 32;
const SMALL_ITERATIONS: usize = 10;
const BIG_ITERATIONS: usize = 2;
/// The estimate is smooth, so it is solved on at most this many pixels.
const MAX_PIXELS: usize = 4_000_000;

fn nearest(src: &[f32], sw: usize, sh: usize, ch: usize, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h * ch];
    for y in 0..h {
        let sy = (y * sh / h).min(sh - 1);
        for x in 0..w {
            let sx = (x * sw / w).min(sw - 1);
            out[(y * w + x) * ch..(y * w + x + 1) * ch].copy_from_slice(&src[(sy * sw + sx) * ch..(sy * sw + sx + 1) * ch]);
        }
    }
    out
}

/// Foreground and background colour for every pixel of an RGB 0..1 `image` with opacity `alpha`.
fn estimate(image: &[f32], alpha: &[f32], w0: usize, h0: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut fg_sum, mut bg_sum, mut fg_weight, mut bg_weight) = ([0f64; 3], [0f64; 3], 0f64, 0f64);
    for (px, &a) in image.as_chunks::<3>().0.iter().zip(alpha) {
        for c in 0..3 {
            fg_sum[c] += f64::from(px[c] * a);
            bg_sum[c] += f64::from(px[c] * (1.0 - a));
        }
        fg_weight += f64::from(a);
        bg_weight += f64::from(1.0 - a);
    }
    let mut fg: Vec<f32> = fg_sum.iter().map(|s| (s / fg_weight.max(1e-6)) as f32).collect();
    let mut bg: Vec<f32> = bg_sum.iter().map(|s| (s / bg_weight.max(1e-6)) as f32).collect();
    let (mut pw, mut ph) = (1, 1);

    let levels = (w0.max(h0) as f32).log2().ceil().max(1.0) as usize;
    for level in 0..=levels {
        let t = level as f32 / levels as f32;
        let w = ((w0 as f32).powf(t).round() as usize).clamp(1, w0);
        let h = ((h0 as f32).powf(t).round() as usize).clamp(1, h0);
        let image_l = nearest(image, w0, h0, 3, w, h);
        let alpha_l = nearest(alpha, w0, h0, 1, w, h);
        let mut fg_prev = nearest(&fg, pw, ph, 3, w, h);
        let mut bg_prev = nearest(&bg, pw, ph, 3, w, h);
        fg = vec![0f32; w * h * 3];
        bg = vec![0f32; w * h * 3];

        let iterations = if w > SMALL_SIZE || h > SMALL_SIZE { BIG_ITERATIONS } else { SMALL_ITERATIONS };
        for _ in 0..iterations {
            fg.par_chunks_mut(w * 3).zip(bg.par_chunks_mut(w * 3)).enumerate().for_each(|(y, (fg_row, bg_row))| {
                for x in 0..w {
                    let i = y * w + x;
                    let a0 = alpha_l[i];
                    let a1 = 1.0 - a0;
                    let (mut a00, a01, mut a11) = (a0 * a0, a0 * a1, a1 * a1);
                    let mut b0: [f32; 3] = std::array::from_fn(|c| a0 * image_l[i * 3 + c]);
                    let mut b1: [f32; 3] = std::array::from_fn(|c| a1 * image_l[i * 3 + c]);
                    let around = [
                        (x.saturating_sub(1), y),
                        ((x + 1).min(w - 1), y),
                        (x, y.saturating_sub(1)),
                        (x, (y + 1).min(h - 1)),
                    ];
                    for (nx, ny) in around {
                        let j = ny * w + nx;
                        // Neighbours with the same opacity pull harder: colour is smooth where opacity is.
                        let weight = REGULARIZATION + (a0 - alpha_l[j]).abs();
                        a00 += weight;
                        a11 += weight;
                        for c in 0..3 {
                            b0[c] += weight * fg_prev[j * 3 + c];
                            b1[c] += weight * bg_prev[j * 3 + c];
                        }
                    }
                    let inv = 1.0 / (a00 * a11 - a01 * a01);
                    for c in 0..3 {
                        fg_row[x * 3 + c] = (inv * (a11 * b0[c] - a01 * b1[c])).clamp(0.0, 1.0);
                        bg_row[x * 3 + c] = (inv * (a00 * b1[c] - a01 * b0[c])).clamp(0.0, 1.0);
                    }
                }
            });
            fg_prev.copy_from_slice(&fg);
            bg_prev.copy_from_slice(&bg);
        }
        (pw, ph) = (w, h);
    }
    (fg, bg)
}

/// The picture with `alpha` (0..1 per pixel) as its opacity. With `decontaminate`, half-transparent
/// pixels get their estimated foreground colour; solid pixels are never changed.
pub fn cutout(rgb: &RgbImage, alpha: &[f32], decontaminate: bool) -> RgbaImage {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let mut out = vec![0u8; w * h * 4];
    let pixels = rgb.as_raw();
    let quantize = |a: f32| (a * 255.0 + 0.5) as u8;

    let partial = decontaminate && alpha.iter().any(|&a| a > 0.0 && a < 1.0);
    if !partial {
        out.par_chunks_mut(4).zip(pixels.par_chunks(3)).zip(alpha.par_iter()).for_each(|((o, px), &a)| {
            let a = quantize(a);
            if a > 0 {
                o[..3].copy_from_slice(px);
                o[3] = a;
            }
        });
        return RgbaImage::from_raw(w as u32, h as u32, out).expect("buffer matches the picture");
    }

    let scale = (MAX_PIXELS as f64 / (w * h) as f64).sqrt().min(1.0);
    let (sw, sh) = (((w as f64 * scale).round() as usize).max(1), ((h as f64 * scale).round() as usize).max(1));
    let (small_rgb, small_alpha): (Vec<f32>, Vec<f32>) = if scale < 1.0 {
        let small = imageops::resize(rgb, sw as u32, sh as u32, imageops::FilterType::Triangle);
        let (tx, ty) = (Taps::new(sw, w), Taps::new(sh, h));
        let a = (0..sw * sh).into_par_iter().map(|i| bilinear(alpha, w, 1, 0, tx.at(i % sw), ty.at(i / sw))).collect();
        (small.as_raw().iter().map(|&v| f32::from(v) / 255.0).collect(), a)
    } else {
        (pixels.iter().map(|&v| f32::from(v) / 255.0).collect(), alpha.to_vec())
    };
    let (fg, bg) = estimate(&small_rgb, &small_alpha, sw, sh);

    let (tx, ty) = (Taps::new(w, sw), Taps::new(h, sh));
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        let t_y = ty.at(y);
        for x in 0..w {
            let i = y * w + x;
            let a8 = quantize(alpha[i]);
            let o = &mut row[x * 4..x * 4 + 4];
            if a8 == 0 {
                continue;
            }
            o[3] = a8;
            if a8 == 255 {
                o[..3].copy_from_slice(&pixels[i * 3..i * 3 + 3]);
                continue;
            }
            let a = alpha[i];
            let t_x = tx.at(x);
            for c in 0..3 {
                let f = bilinear(&fg, sw, 3, c, t_x, t_y);
                let b = bilinear(&bg, sw, 3, c, t_x, t_y);
                let seen = f32::from(pixels[i * 3 + c]) / 255.0;
                // What the estimate fails to explain of this pixel belongs to the foreground in
                // proportion to its opacity (Forte & Pitié, "Blur Fusion", 2021).
                let exact = f + a * (seen - a * f - (1.0 - a) * b);
                o[c] = (exact.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    RgbaImage::from_raw(w as u32, h as u32, out).expect("buffer matches the picture")
}
