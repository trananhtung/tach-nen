//! Everything around the model, on pictures made here so no model file is needed.

use std::fs;

use image::{Rgb, RgbImage, RgbaImage};
use tachnen_core::batch::{self, Report};
use tachnen_core::engine::Matte;
use tachnen_core::{Background, Format, ModelId, Options, foreground, matte, picture};

/// A red subject on a blue ground with a soft vertical edge `soft` pixels wide in the middle.
fn scene(w: u32, h: u32, soft: f32) -> (RgbImage, Vec<f32>) {
    let (fg, bg) = ([220f32, 40.0, 30.0], [20f32, 60.0, 200.0]);
    let mut alpha = Vec::new();
    let rgb = RgbImage::from_fn(w, h, |x, _| {
        let a = (0.5 + (w as f32 / 2.0 - x as f32) / soft).clamp(0.0, 1.0);
        alpha.push(a);
        Rgb(std::array::from_fn(|c| (a * fg[c] + (1.0 - a) * bg[c]).round() as u8))
    });
    (rgb, alpha)
}

#[test]
fn options_arrive_from_the_window_as_written_there() {
    let json = r#"{"model":"lite","refineEdges":true,"decontaminate":false,"background":{"kind":"color","rgb":[255,0,10]},"format":"webp"}"#;
    let options: Options = serde_json::from_str(json).unwrap();
    assert_eq!(options.model, ModelId::Lite);
    assert!(options.refine_edges && !options.decontaminate);
    assert_eq!(options.background, Background::Color([255, 0, 10]));
    assert_eq!(options.format, Format::Webp);

    let json = r#"{"model":"matting","refineEdges":false,"decontaminate":true,"background":{"kind":"transparent"},"format":"jpg"}"#;
    let options: Options = serde_json::from_str(json).unwrap();
    assert_eq!(options.background, Background::Transparent);
}

#[test]
fn reports_reach_the_window_with_their_state() {
    let done = Report::Done { output: "a.png".into(), width: 3, height: 2, millis: 9 };
    assert_eq!(
        serde_json::to_string(&done).unwrap(),
        r#"{"state":"done","output":"a.png","width":3,"height":2,"millis":9}"#
    );
    let working = Report::Working { step: batch::Step::Loading };
    assert_eq!(serde_json::to_string(&working).unwrap(), r#"{"state":"working","step":"loading"}"#);
}

#[test]
fn edge_pixels_lose_the_old_background_colour() {
    let (rgb, alpha) = scene(96, 48, 12.0);
    let kept = foreground::cutout(&rgb, &alpha, false);
    let cleaned = foreground::cutout(&rgb, &alpha, true);
    // How far half-transparent pixels are from the true red subject.
    let error = |cut: &RgbaImage| {
        let (mut sum, mut n) = (0f32, 0);
        for px in cut.pixels().filter(|p| p[3] > 25 && p[3] < 255) {
            sum += (f32::from(px[0]) - 220.0).abs() + (f32::from(px[1]) - 40.0).abs() + (f32::from(px[2]) - 30.0).abs();
            n += 1;
        }
        assert!(n > 0, "the scene has a soft edge");
        sum / n as f32
    };
    assert!(error(&kept) > 60.0, "without cleaning the edge is a mix: {}", error(&kept));
    assert!(error(&cleaned) < 15.0, "cleaned edge should be the subject's colour: {}", error(&cleaned));
    // Solid pixels are the original ones, clear pixels are empty.
    assert_eq!(cleaned.get_pixel(0, 0).0, [220, 40, 30, 255]);
    assert_eq!(cleaned.get_pixel(95, 0).0, [0, 0, 0, 0]);
}

#[test]
fn a_small_matte_follows_the_edges_of_the_large_picture() {
    // The picture has a hard edge at x = 203; the matte is eight times smaller, so its edge is blurred.
    let (w, h, edge) = (400usize, 80usize, 203usize);
    let rgb = RgbImage::from_fn(w as u32, h as u32, |x, _| if (x as usize) < edge { Rgb([230, 220, 210]) } else { Rgb([30, 40, 60]) });
    let (sw, sh) = (50usize, 10usize);
    let (mut alpha, mut guide) = (Vec::new(), Vec::new());
    for _ in 0..sh {
        for x in 0..sw {
            // Share of this matte pixel's eight picture pixels that belong to the subject.
            let inside = (edge as f32 - (x * 8) as f32).clamp(0.0, 8.0) / 8.0;
            alpha.push(inside);
            for c in 0..3 {
                let (fg, bg) = ([230f32, 220.0, 210.0][c], [30f32, 40.0, 60.0][c]);
                guide.push((inside * fg + (1.0 - inside) * bg) / 255.0);
            }
        }
    }
    let small = Matte { w: sw, h: sh, alpha, guide };
    let error = |got: &[f32]| {
        got.iter().enumerate().map(|(i, a)| (a - if i % w < edge { 1.0 } else { 0.0 }).abs()).sum::<f32>() / (h as f32)
    };
    let stretched = error(&matte::upscale(&small, &rgb, false));
    let following = error(&matte::upscale(&small, &rgb, true));
    assert!(following < stretched * 0.5, "following edges {following} should beat stretching {stretched}");
}

#[test]
fn saved_pictures_keep_their_transparency_or_get_the_chosen_ground() {
    let dir = tempfile::tempdir().unwrap();
    let (rgb, alpha) = scene(40, 20, 6.0);
    let cut = foreground::cutout(&rgb, &alpha, true);

    let png = dir.path().join("a.png");
    picture::save(&cut, None, &png, Format::Png, Background::Transparent).unwrap();
    assert_eq!(image::open(&png).unwrap().into_rgba8(), cut);

    let webp = dir.path().join("a.webp");
    picture::save(&cut, None, &webp, Format::Webp, Background::Transparent).unwrap();
    assert_eq!(image::open(&webp).unwrap().into_rgba8(), cut);

    let flat = dir.path().join("b.png");
    picture::save(&cut, None, &flat, Format::Png, Background::Color([0, 255, 0])).unwrap();
    let flat = image::open(&flat).unwrap();
    assert!(!flat.color().has_alpha());
    assert_eq!(flat.into_rgb8().get_pixel(39, 0).0, [0, 255, 0]);

    // JPG has no transparency, so an unset ground becomes white.
    let jpg = dir.path().join("a.jpg");
    picture::save(&cut, None, &jpg, Format::Jpg, Background::Transparent).unwrap();
    let corner = image::open(&jpg).unwrap().into_rgb8().get_pixel(39, 19).0;
    assert!(corner.iter().all(|&v| v > 245), "{corner:?}");
    assert!(fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part")));

    assert!(picture::preview(&png, 16).unwrap().starts_with(b"\x89PNG"));
    assert!(picture::preview(&jpg, 16).unwrap().starts_with(&[0xFF, 0xD8]));
}

#[test]
fn folders_are_searched_but_earlier_results_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let (rgb, _) = scene(8, 8, 2.0);
    for path in ["a.jpg", "deep/b.PNG", "tach-nen/a.png", "notes.txt"] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if path.extension().unwrap() == "txt" {
            fs::write(&path, "x").unwrap();
        } else {
            rgb.save_with_format(&path, image::ImageFormat::Png).unwrap();
        }
    }
    let items = batch::scan(&[dir.path().to_path_buf(), dir.path().join("a.jpg")]);
    let names: Vec<_> = items.iter().map(|i| i.subdir.join(i.path.file_name().unwrap())).collect();
    assert_eq!(names, [std::path::PathBuf::from("a.jpg"), "deep/b.PNG".into()]);
    assert!(items.iter().all(|i| i.base == dir.path() && i.size > 0));
}
