use crate::config::{ClientConfig, SyncRoot};
use crate::log::log_msg;
use crate::scanner::{is_ignored, FileEntry};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub type DynError = Box<dyn std::error::Error>;
pub type SyncResult<T> = Result<T, DynError>;

#[derive(Serialize)]
struct DiffRequest {
    device_id: String,
    last_sync_at: u64,
    files: Vec<FileEntry>,
}

#[derive(Deserialize)]
struct DiffResponse {
    server_time: u64,
    to_upload: Vec<String>,
    to_download: Vec<String>,
}

fn resolve_local_path(roots: &[SyncRoot], logical_path: &str) -> Option<PathBuf> {
    let (prefix, rel) = logical_path.split_once('/')?;
    for root_cfg in roots {
        if root_cfg.prefix == prefix {
            let base = root_cfg.path.trim_end_matches('/');
            return Some(PathBuf::from(format!("{}/{}", base, rel)));
        }
    }
    None
}

pub fn run_sync(
    config: &ClientConfig,
    account_id: &str,
    last_sync_at: u64,
    manifest: &[FileEntry],
) -> SyncResult<(usize, usize, u64)> {
    let diff_url = format!("{}/api/{}/sync/diff", config.server_url, account_id);
    let req_body = DiffRequest {
        device_id: config.device_id.clone(),
        last_sync_at,
        files: manifest.to_vec(),
    };

    let resp = ureq::post(&diff_url).send_json(&req_body).map_err(|e| match e {
        ureq::Error::Status(code, r) => {
            format!("HTTP {}: {}", code, r.into_string().unwrap_or_default())
        }
        other => other.to_string(),
    })?;
    let diff: DiffResponse = resp.into_json()?;

    let upload_queue: Vec<&String> = diff
        .to_upload
        .iter()
        .filter(|p| !is_ignored(p, &config.ignore))
        .collect();

    let download_queue: Vec<&String> = diff
        .to_download
        .iter()
        .filter(|p| !is_ignored(p, &config.ignore))
        .collect();

    let total_up = upload_queue.len();
    let total_down = download_queue.len();
    log_msg(&format!("Queue: {} upload, {} download\n", total_up, total_down));

    // Build a quick lookup map from logical_path -> mtime_ms
    let mtime_map: std::collections::HashMap<&str, u64> = manifest
        .iter()
        .map(|f| (f.path.as_str(), f.mtime_ms))
        .collect();

    for (i, logical_path) in upload_queue.iter().enumerate() {
        crate::keep_awake();
        if let Some(local_path) = resolve_local_path(&config.roots, logical_path) {
            let mtime_ms = mtime_map.get(logical_path.as_str()).copied().unwrap_or(0);
            log_msg(&format!("[UP {}/{}] {}\n", i + 1, total_up, logical_path));
            upload_file(config, account_id, logical_path, &local_path, mtime_ms)?;
        }
    }

    for (i, logical_path) in download_queue.iter().enumerate() {
        crate::keep_awake();
        if let Some(local_path) = resolve_local_path(&config.roots, logical_path) {
            log_msg(&format!("[DN {}/{}] {}\n", i + 1, total_down, logical_path));
            download_file_in_place(config, account_id, logical_path, &local_path)?;
        }
    }

    Ok((total_up, total_down, diff.server_time))
}

fn upload_file(
    config: &ClientConfig,
    account_id: &str,
    logical_path: &str,
    local_path: &Path,
    mtime_ms: u64,
) -> SyncResult<()> {
    let url = format!("{}/api/{}/files/{}", config.server_url, account_id, logical_path);
    let file = File::open(local_path)?;
    ureq::put(&url)
        .set("X-Device-Id", &config.device_id)
        .set("X-File-Mtime", &mtime_ms.to_string())
        .send(file)?;
    Ok(())
}
fn download_file_in_place(
    config: &ClientConfig,
    account_id: &str,
    logical_path: &str,
    local_path: &Path,
) -> SyncResult<()> {
    /*
    if let Some(parent) = local_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let url = format!("{}/api/{}/files/{}", config.server_url, account_id, logical_path);
    let resp = ureq::get(&url).call()?;

    // Read X-File-Mtime before consuming resp with into_reader()
    let mtime_ms: Option<u64> = resp
        .header("X-File-Mtime")
        .and_then(|v| v.parse::<u64>().ok());

    let mut reader = resp.into_reader();
    {
        let mut out_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(local_path)?;

        let mut buf = [0u8; 8192];
        loop {
            crate::keep_awake();
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.flush()?;
    } // Drop out_file so the handle is closed before updating mtime

    if let Some(ms) = mtime_ms {
        if ms > 0 {
            let target_time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms);
            if let Ok(f) = File::options().write(true).open(local_path) {
                let _ = f.set_modified(target_time);
            }
        }
    }
    */
    Ok(())
}

