//! The models the app can use and how to fetch them. All are official BiRefNet exports (MIT).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelId {
    Lite,
    General,
    Matting,
}

pub struct Spec {
    pub id: ModelId,
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

const BASE: &str = "https://github.com/ZhengPeng7/BiRefNet/releases/download/v1/";

pub const SPECS: [Spec; 3] = [
    Spec {
        id: ModelId::Lite,
        file: "BiRefNet-general-bb_swin_v1_tiny-epoch_232.onnx",
        size: 224_005_088,
        sha256: "5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333",
    },
    Spec {
        id: ModelId::General,
        file: "BiRefNet-general-epoch_244.onnx",
        size: 972_666_916,
        sha256: "58f621f00f5d756097615970a88a791584600dcf7c45b18a0a6267535a1ebd3c",
    },
    Spec {
        id: ModelId::Matting,
        file: "BiRefNet-matting-epoch_100.onnx",
        size: 972_667_742,
        sha256: "6065d27c615ea27308f5b88598dd8db116eb07436c7a323ca40d13b2866c309e",
    },
];

impl ModelId {
    pub fn spec(self) -> &'static Spec {
        SPECS.iter().find(|s| s.id == self).expect("every model has a spec")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub id: ModelId,
    pub size: u64,
    pub installed: bool,
}

pub fn path(dir: &Path, id: ModelId) -> PathBuf {
    dir.join(id.spec().file)
}

/// A model counts as installed when its file has the expected length; the hash was checked on download.
pub fn installed(dir: &Path, id: ModelId) -> bool {
    fs::metadata(path(dir, id)).is_ok_and(|m| m.len() == id.spec().size)
}

pub fn status(dir: &Path) -> Vec<Status> {
    SPECS.iter().map(|s| Status { id: s.id, size: s.size, installed: installed(dir, s.id) }).collect()
}

fn hash(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Asked for at a time, so a stalled connection costs one piece and stopping takes effect soon.
const PIECE: u64 = 16 << 20;
/// How long one request may take. A slow connection is cut off here and carries on where it was.
const PATIENCE: Duration = Duration::from_secs(30);
/// Requests in a row that may bring nothing before giving up.
const ATTEMPTS: u32 = 4;

/// Appends bytes `from..=to` of `url` to `file`, counting what arrived even when it then fails.
fn fetch(
    agent: &ureq::Agent,
    url: &str,
    (from, to): (u64, u64),
    file: &mut File,
    cancel: &AtomicBool,
    arrived: &mut dyn FnMut(u64),
) -> std::result::Result<(), String> {
    let mut response =
        agent.get(url).header("Range", format!("bytes={from}-{to}")).call().map_err(|e| e.to_string())?;
    if response.status().as_u16() != 206 {
        return Err(format!("máy chủ trả lời {}", response.status()));
    }
    let mut reader = response.body_mut().as_reader().take(to - from + 1);
    let mut buf = vec![0u8; 1 << 16];
    while !cancel.load(Ordering::SeqCst) {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("không ghi được file: {e}"))?;
        arrived(n as u64);
    }
    Ok(())
}

/// Downloads a model, continuing a partial file, and keeps it only if its SHA-256 matches.
/// Returns `Ok(false)` when cancelled; the partial file stays for the next attempt.
pub fn download(dir: &Path, id: ModelId, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<bool> {
    let spec = id.spec();
    if installed(dir, id) {
        return Ok(true);
    }
    let unwritable = |e: std::io::Error| format!("Không ghi được file model: {e}");
    fs::create_dir_all(dir).map_err(unwritable)?;
    let part = dir.join(format!("{}.part", spec.file));
    let mut file = OpenOptions::new().create(true).append(true).open(&part).map_err(unwritable)?;
    let mut have = file.metadata().map_err(unwritable)?.len();
    if have > spec.size {
        file.set_len(0).map_err(unwritable)?;
        have = 0;
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(PATIENCE))
        .timeout_recv_body(Some(PATIENCE))
        .build()
        .into();
    let url = format!("{BASE}{}", spec.file);
    let mut empty = 0;
    while have < spec.size {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let before = have;
        let to = (have + PIECE).min(spec.size) - 1;
        let outcome = fetch(&agent, &url, (have, to), &mut file, cancel, &mut |n| {
            have += n;
            progress(have, spec.size);
        });
        if have > before {
            empty = 0;
        } else if let Err(e) = outcome {
            empty += 1;
            if empty >= ATTEMPTS {
                return Err(format!("Không tải được model: {e}"));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    file.sync_all().map_err(unwritable)?;
    drop(file);

    if hash(&part).map_err(|e| e.to_string())? != spec.sha256 {
        let _ = fs::remove_file(&part);
        return Err("File model tải về không khớp bản gốc. Hãy tải lại.".into());
    }
    fs::rename(&part, path(dir, id)).map_err(|e| format!("Không lưu được file model: {e}"))?;
    Ok(true)
}
