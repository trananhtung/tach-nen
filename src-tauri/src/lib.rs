use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tachnen_core::batch::{self, Item, Report};
use tachnen_core::engine::Engine;
use tachnen_core::models::{self, Status};
use tachnen_core::{Background, Format, ModelId, Options, picture};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

/// Long side of the pictures shown in the window.
const PREVIEW_SIDE: u32 = 1600;

#[derive(Default)]
struct Job {
    running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    /// Kept between runs so the model is read from disk once.
    engine: Arc<Mutex<Option<Engine>>>,
    downloading: AtomicBool,
    cancel_download: AtomicBool,
}

#[derive(Clone, Serialize)]
struct Progress {
    index: usize,
    report: Report,
}

#[derive(Clone, Serialize)]
struct Download {
    model: ModelId,
    received: u64,
    total: u64,
}

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir().map_err(|e| format!("Không tìm được thư mục dữ liệu: {e}"))?;
    Ok(data.join("models"))
}

#[tauri::command(async)]
fn scan(paths: Vec<PathBuf>) -> Vec<Item> {
    batch::scan(&paths)
}

/// Pictures and folders the app was started with, as when a file is opened with it.
#[tauri::command]
fn opened() -> Vec<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect()
}

#[tauri::command(async)]
fn model_status(app: AppHandle) -> Result<Vec<Status>, String> {
    Ok(models::status(&models_dir(&app)?))
}

/// Resolves to `false` when the download was cancelled.
#[tauri::command(async)]
fn download(app: AppHandle, job: State<'_, Job>, model: ModelId) -> Result<bool, String> {
    if job.downloading.swap(true, Ordering::SeqCst) {
        return Err("Đang tải một model khác".into());
    }
    job.cancel_download.store(false, Ordering::SeqCst);
    let last = Mutex::new(Instant::now() - Duration::from_secs(1));
    let result = models_dir(&app).and_then(|dir| {
        models::download(&dir, model, &job.cancel_download, &|received, total| {
            let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
            if received == total || last.elapsed() >= Duration::from_millis(100) {
                *last = Instant::now();
                let _ = app.emit("download", Download { model, received, total });
            }
        })
    });
    job.downloading.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
fn cancel_download(job: State<'_, Job>) {
    job.cancel_download.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn start(
    app: AppHandle,
    job: State<'_, Job>,
    items: Vec<Item>,
    out_dir: Option<PathBuf>,
    options: Options,
) -> Result<(), String> {
    let dir = models_dir(&app)?;
    if job.running.swap(true, Ordering::SeqCst) {
        return Err("Đang tách nền, vui lòng đợi".into());
    }
    job.cancel.store(false, Ordering::SeqCst);
    let (running, cancel, engine) = (job.running.clone(), job.cancel.clone(), job.engine.clone());
    std::thread::spawn(move || {
        let report = |index: usize, report: Report| {
            let _ = app.emit("progress", Progress { index, report });
        };
        let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        let ready = match engine.as_mut() {
            Some(_) => Ok(()),
            None => Engine::new().map(|e| *engine = Some(e)),
        };
        match (ready, engine.as_mut()) {
            (Ok(()), Some(engine)) => batch::run(engine, &dir, &items, out_dir.as_deref(), options, &cancel, &report),
            (Err(message), _) => (0..items.len()).for_each(|i| report(i, Report::Failed { message: message.clone() })),
            (Ok(()), None) => unreachable!("the engine was just created"),
        }
        running.store(false, Ordering::SeqCst);
        let _ = app.emit("finished", ());
    });
    Ok(())
}

#[tauri::command]
fn cancel(job: State<'_, Job>) {
    job.cancel.store(true, Ordering::SeqCst);
}

/// The picture as PNG or JPEG bytes, small enough to show quickly.
#[tauri::command(async)]
fn preview(path: PathBuf) -> Result<Response, String> {
    picture::preview(&path, PREVIEW_SIDE).map(Response::new)
}

/// `TachNen --smoke <models dir> <input> <output dir>`: fetches the small model if it is missing and
/// cuts the input out without a window, to check an installed copy end to end.
fn smoke(models_dir: &Path, input: PathBuf, output: &Path) -> i32 {
    let model = ModelId::Lite;
    if let Err(e) = models::download(models_dir, model, &AtomicBool::new(false), &|_, _| {}) {
        eprintln!("{e}");
        return 1;
    }
    let mut engine = match Engine::new() {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let items = batch::scan(&[input]);
    let failed = AtomicBool::new(items.is_empty());
    for format in [Format::Png, Format::Webp, Format::Jpg] {
        let options =
            Options { model, refine_edges: true, decontaminate: true, background: Background::Transparent, format };
        batch::run(&mut engine, models_dir, &items, Some(output), options, &AtomicBool::new(false), &|_, report| {
            match report {
                Report::Working { .. } => {}
                Report::Done { output, .. } => println!("{}", output.display()),
                Report::Failed { message } => {
                    eprintln!("{message}");
                    failed.store(true, Ordering::SeqCst);
                }
                Report::Cancelled => failed.store(true, Ordering::SeqCst),
            }
        });
    }
    i32::from(failed.into_inner())
}

pub fn run() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [flag, models_dir, input, output] = args.as_slice()
        && flag == "--smoke"
    {
        std::process::exit(smoke(Path::new(models_dir), input.into(), Path::new(output)));
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Job::default())
        .invoke_handler(tauri::generate_handler![
            scan,
            opened,
            model_status,
            download,
            cancel_download,
            start,
            cancel,
            preview
        ])
        .run(tauri::generate_context!())
        .expect("không khởi động được ứng dụng");
}
