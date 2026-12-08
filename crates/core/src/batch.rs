//! Finding pictures and cutting them out one after another.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::engine::Engine;
use crate::picture::{self, EXTENSIONS, Picture};
use crate::{Options, Result, foreground, matte, models};

/// Folder created next to the originals when no destination is chosen.
pub const OUTPUT_DIR: &str = "tach-nen";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub path: PathBuf,
    /// Folder the picture was added from; results go to `base/tach-nen` by default.
    pub base: PathBuf,
    /// Where the picture sits below `base`, repeated in the destination.
    pub subdir: PathBuf,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// Reading the model file, only before the first picture.
    Loading,
    Cutting,
    Saving,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "lowercase", tag = "state")]
pub enum Report {
    Working { step: Step },
    Done { output: PathBuf, width: u32, height: u32, millis: u64 },
    Failed { message: String },
    Cancelled,
}

fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Pictures among `paths`, looking into folders but not into earlier results.
pub fn scan(paths: &[PathBuf]) -> Vec<Item> {
    let mut items = Vec::new();
    for path in paths {
        if path.is_dir() {
            let walk = WalkDir::new(path).sort_by_file_name().into_iter();
            for entry in walk.filter_entry(|e| e.file_name() != OUTPUT_DIR).flatten() {
                if entry.file_type().is_file() && is_picture(entry.path()) {
                    let below = entry.path().parent().and_then(|p| p.strip_prefix(path).ok());
                    items.push(Item {
                        path: entry.path().to_path_buf(),
                        base: path.clone(),
                        subdir: below.map(Path::to_path_buf).unwrap_or_default(),
                        size: entry.metadata().map(|m| m.len()).unwrap_or(0),
                    });
                }
            }
        } else if is_picture(path) {
            items.push(Item {
                path: path.clone(),
                base: path.parent().map(Path::to_path_buf).unwrap_or_default(),
                subdir: PathBuf::new(),
                size: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            });
        }
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.path.clone()));
    items
}

/// A name in `dir` that is not taken yet: `name.png`, then `name (2).png`, and so on.
fn free_name(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).{extension}"));
        n += 1;
    }
    path
}

/// The subject of `picture` with its background made transparent. The model must be loaded.
pub fn cut(engine: &mut Engine, picture: &Picture, options: Options) -> Result<RgbaImage> {
    let small = engine.matte(&picture.rgb)?;
    let alpha = matte::upscale(&small, &picture.rgb, options.refine_edges);
    Ok(foreground::cutout(&picture.rgb, &alpha, options.decontaminate))
}

/// Cuts out every item, reporting each one as it goes. Never overwrites a file.
pub fn run(
    engine: &mut Engine,
    models_dir: &Path,
    items: &[Item],
    out_dir: Option<&Path>,
    options: Options,
    cancel: &AtomicBool,
    report: &dyn Fn(usize, Report),
) {
    for (index, item) in items.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            report(index, Report::Cancelled);
            continue;
        }
        let started = Instant::now();
        let outcome = (|| -> Result<Report> {
            if !engine.is_loaded(options.model) {
                if !models::installed(models_dir, options.model) {
                    return Err("Chưa tải model này".into());
                }
                report(index, Report::Working { step: Step::Loading });
                engine.load(options.model, &models::path(models_dir, options.model))?;
            }
            report(index, Report::Working { step: Step::Cutting });
            let picture = picture::load(&item.path)?;
            let result = cut(engine, &picture, options)?;
            report(index, Report::Working { step: Step::Saving });
            let dir = out_dir.map_or_else(|| item.base.join(OUTPUT_DIR), Path::to_path_buf).join(&item.subdir);
            fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục kết quả: {e}"))?;
            let stem = item.path.file_stem().and_then(|s| s.to_str()).unwrap_or("anh");
            let output = free_name(&dir, stem, options.format.extension());
            picture::save(&result, picture.icc.as_deref(), &output, options.format, options.background)?;
            Ok(Report::Done {
                output,
                width: result.width(),
                height: result.height(),
                millis: started.elapsed().as_millis() as u64,
            })
        })();
        report(index, outcome.unwrap_or_else(|message| Report::Failed { message }));
    }
}
