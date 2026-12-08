//! Reading pictures the way they are meant to be seen, and writing the result.

use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, RgbImage, RgbaImage, imageops};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Result;

pub const EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "jfif", "png", "webp", "bmp", "tif", "tiff"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Webp,
    /// Has no transparency, so the subject is put on the chosen colour, or white.
    Jpg,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "rgb")]
pub enum Background {
    Transparent,
    Color([u8; 3]),
}

pub struct Picture {
    pub rgb: RgbImage,
    /// Colour profile of the file, carried over so colours stay the same.
    pub icc: Option<Vec<u8>>,
}

fn decode(path: &Path) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| format!("Không mở được ảnh: {e}"))?;
    let broken = |_| "File ảnh bị hỏng hoặc không được hỗ trợ".to_string();
    let mut decoder = reader.into_decoder().map_err(broken)?;
    let icc = decoder.icc_profile().ok().flatten();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(broken)?;
    picture.apply_orientation(orientation);
    Ok((picture, icc))
}

/// Upright, 8 bits per channel.
pub fn load(path: &Path) -> Result<Picture> {
    let (picture, icc) = decode(path)?;
    Ok(Picture { rgb: picture.into_rgb8(), icc })
}

fn flatten(cut: &RgbaImage, colour: [u8; 3]) -> RgbImage {
    let mut out = vec![0u8; cut.width() as usize * cut.height() as usize * 3];
    out.par_chunks_mut(3).zip(cut.as_raw().par_chunks(4)).for_each(|(o, px)| {
        let a = u32::from(px[3]);
        for c in 0..3 {
            o[c] = ((u32::from(px[c]) * a + u32::from(colour[c]) * (255 - a) + 127) / 255) as u8;
        }
    });
    RgbImage::from_raw(cut.width(), cut.height(), out).expect("buffer matches the picture")
}

fn encode<W: Write>(to: W, cut: &RgbaImage, icc: Option<&[u8]>, format: Format, background: Background) -> image::ImageResult<()> {
    let colour = match (background, format) {
        (Background::Color(c), _) => Some(c),
        (Background::Transparent, Format::Jpg) => Some([255; 3]),
        (Background::Transparent, _) => None,
    };
    let flat = colour.map(|c| flatten(cut, c));
    let (data, kind): (&[u8], _) = match &flat {
        Some(rgb) => (rgb.as_raw(), ExtendedColorType::Rgb8),
        None => (cut.as_raw(), ExtendedColorType::Rgba8),
    };
    let (w, h) = cut.dimensions();
    // A format that cannot carry the profile still gives a usable picture.
    let profile = icc.map(<[u8]>::to_vec);
    match format {
        Format::Png => {
            let mut encoder = PngEncoder::new_with_quality(to, CompressionType::Default, FilterType::Adaptive);
            if let Some(p) = profile {
                let _ = encoder.set_icc_profile(p);
            }
            encoder.write_image(data, w, h, kind)
        }
        Format::Webp => {
            let mut encoder = WebPEncoder::new_lossless(to);
            if let Some(p) = profile {
                let _ = encoder.set_icc_profile(p);
            }
            encoder.write_image(data, w, h, kind)
        }
        Format::Jpg => {
            let mut encoder = JpegEncoder::new_with_quality(to, 95);
            if let Some(p) = profile {
                let _ = encoder.set_icc_profile(p);
            }
            encoder.write_image(data, w, h, kind)
        }
    }
}

/// Writes next to the destination first, so a failure never leaves half a picture under the final name.
pub fn save(cut: &RgbaImage, icc: Option<&[u8]>, path: &Path, format: Format, background: Background) -> Result<()> {
    let fail = |e: &dyn std::fmt::Display| format!("Không lưu được ảnh: {e}");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let part = path.with_extension(format!("{}.part", format.extension()));
    let written = (|| -> Result<()> {
        let mut file = BufWriter::new(File::create(&part).map_err(|e| fail(&e))?);
        encode(&mut file, cut, icc, format, background).map_err(|e| fail(&e))?;
        file.flush().map_err(|e| fail(&e))?;
        fs::rename(&part, path).map_err(|e| fail(&e))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// A copy no larger than `max` on its long side for showing in the window: PNG when the picture
/// has transparency, JPEG otherwise.
pub fn preview(path: &Path, max: u32) -> Result<Vec<u8>> {
    let (mut picture, _) = decode(path)?;
    if picture.width().max(picture.height()) > max {
        picture = picture.resize(max, max, imageops::FilterType::Triangle);
    }
    let mut out = Cursor::new(Vec::new());
    let fail = |e: image::ImageError| format!("Không tạo được ảnh xem trước: {e}");
    if picture.color().has_alpha() {
        let rgba = picture.into_rgba8();
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
            .write_image(rgba.as_raw(), rgba.width(), rgba.height(), ExtendedColorType::Rgba8)
            .map_err(fail)?;
    } else {
        let rgb = picture.into_rgb8();
        JpegEncoder::new_with_quality(&mut out, 88)
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
            .map_err(fail)?;
    }
    Ok(out.into_inner())
}
