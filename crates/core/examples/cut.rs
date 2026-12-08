//! Cuts one picture out from the command line and prints how long each step took.
//! `cargo run --release -p tachnen-core --example cut -- <models dir> <lite|general|matting> <in> <out> [--plain] [--halo] [--bg rrggbb]`
//! `--plain` stretches the matte without following edges; `--halo` keeps the original edge colours.
//! `--coarse N` measures edge following: the matte is shrunk to N×N, brought back both ways, and
//! compared with the matte the model really gave.

use std::path::{Path, PathBuf};
use std::time::Instant;

use image::{ImageBuffer, Luma, Rgb, RgbImage, imageops};
use tachnen_core::engine::{Engine, Matte};
use tachnen_core::{Background, Format, ModelId, foreground, matte, models, picture};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, model, input, output, flags @ ..] = args.as_slice() else {
        return Err("usage: cut <models dir> <lite|general|matting> <in> <out> [--plain] [--halo] [--bg rrggbb]".into());
    };
    let model = match model.as_str() {
        "lite" => ModelId::Lite,
        "general" => ModelId::General,
        "matting" => ModelId::Matting,
        other => return Err(format!("unknown model {other}")),
    };
    let has = |flag: &str| flags.iter().any(|f| f == flag);
    let background = match flags.iter().position(|f| f == "--bg").and_then(|i| flags.get(i + 1)) {
        Some(hex) => {
            let v = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
            Background::Color([(v >> 16) as u8, (v >> 8) as u8, v as u8])
        }
        None => Background::Transparent,
    };
    let output = PathBuf::from(output);
    let format = match output.extension().and_then(|e| e.to_str()) {
        Some("webp") => Format::Webp,
        Some("jpg") => Format::Jpg,
        _ => Format::Png,
    };

    let mut clock = Instant::now();
    let mut lap = |what: &str| {
        println!("{what:>10}: {:>6} ms", clock.elapsed().as_millis());
        clock = Instant::now();
    };
    let mut engine = Engine::new()?;
    engine.load(model, &models::path(Path::new(dir), model))?;
    lap("model");
    let picture = picture::load(Path::new(input))?;
    lap("read");
    let small = engine.matte(&picture.rgb)?;
    lap("matte");
    let alpha = match flags.iter().position(|f| f == "--coarse").and_then(|i| flags.get(i + 1)) {
        Some(side) => study(&small, &picture.rgb, side.parse().map_err(|_| "--coarse needs a number")?),
        None => matte::upscale(&small, &picture.rgb, !has("--plain")),
    };
    lap("edges");
    let result = foreground::cutout(&picture.rgb, &alpha, !has("--halo"));
    lap("colour");
    picture::save(&result, picture.icc.as_deref(), &output, format, background)?;
    lap("write");
    println!("{}x{} -> {}", result.width(), result.height(), output.display());
    Ok(())
}

/// Shrinks the matte to `side`×`side` as if the model were that small, and prints how far each way
/// of enlarging it lands from the real matte. Returns the edge-following result.
fn study(m: &Matte, rgb: &RgbImage, side: u32) -> Vec<f32> {
    let alpha = ImageBuffer::<Luma<f32>, _>::from_raw(m.w as u32, m.h as u32, m.alpha.clone()).expect("matte size");
    let guide = ImageBuffer::<Rgb<f32>, _>::from_raw(m.w as u32, m.h as u32, m.guide.clone()).expect("guide size");
    let coarse = Matte {
        w: side as usize,
        h: side as usize,
        alpha: imageops::resize(&alpha, side, side, imageops::FilterType::Triangle).into_raw(),
        guide: imageops::resize(&guide, side, side, imageops::FilterType::Triangle).into_raw(),
    };
    let truth = matte::upscale(m, rgb, false);
    let plain = matte::upscale(&coarse, rgb, false);
    let refined = matte::upscale(&coarse, rgb, true);
    let error = |got: &[f32]| {
        // Only pixels near an edge count; the rest is right either way.
        let (mut sum, mut n) = (0f64, 0u64);
        for ((&t, &p), &g) in truth.iter().zip(&plain).zip(got) {
            if (t > 0.0 && t < 1.0) || (p > 0.0 && p < 1.0) {
                sum += f64::from((t - g).abs());
                n += 1;
            }
        }
        (sum / n.max(1) as f64, n)
    };
    let (plain_error, n) = error(&plain);
    let (refined_error, _) = error(&refined);
    println!("edge pixels {n}: stretched {plain_error:.4}, following edges {refined_error:.4} (mean error, 0..1)");
    refined
}
