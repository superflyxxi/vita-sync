use crate::config::ClientConfig;
use crate::log::log_msg;
use crate::scanner::{is_ignored, FileEntry};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use url::Url;

pub type DynError = Box<dyn std::error::Error>;
pub type SyncResult<T> = Result<T, DynError>;

const IO_BUF_SIZE: usize = 32 * 1024;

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

fn resolve_local_path(sync_dirs: &BTreeMap<String, String>, logical_path: &str) -> Option<PathBuf> {
    let (prefix, rel) = logical_path.split_once('/')?;
    let base = sync_dirs.get(prefix)?.trim_end_matches('/');
    Some(PathBuf::from(format!("{}/{}", base, rel)))
}

fn build_file_url(server_url: &str, account_id: &str, logical_path: &str) -> SyncResult<String> {
    let mut url = Url::parse(server_url)?;
    url.path_segments_mut()
        .map_err(|_| "Server URL cannot be a base")?
        .extend(["api", account_id, "files"])
        .extend(logical_path.split('/'));
    Ok(url.into())
}

pub fn run_sync(
    config: &ClientConfig,
    account_id: &str,
    last_sync_at: u64,
    manifest: &[FileEntry],
) -> SyncResult<(usize, usize, usize, u64)> {
    let agent = ureq::Agent::new_with_defaults();

    let diff_url = format!("{}/api/{}/sync/diff", config.server_url, account_id);
    let req_body = DiffRequest {
        device_id: config.device_id.clone(),
        last_sync_at,
        files: manifest.to_vec(),
    };

    let resp = agent
        .post(&diff_url)
        .send_json(&req_body)
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("HTTP {}", code),
            other => other.to_string(),
        })?;

    let diff: DiffResponse = resp.into_body().read_json()?;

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

    let mtime_map: HashMap<&str, u64> = manifest
        .iter()
        .map(|f| (f.path.as_str(), f.mtime_ms))
        .collect();

    let total_up = upload_queue.len();
    let total_down = download_queue.len();
    let mut up_ok = 0usize;
    let mut down_ok = 0usize;
    let mut failed = 0usize;

    log_msg(&format!("Queue: {} upload, {} download\n", total_up, total_down));

    for (i, logical_path) in upload_queue.iter().enumerate() {
        crate::keep_awake();
        if let Some(local_path) = resolve_local_path(&config.sync_dirs, logical_path) {
            let mtime_ms = mtime_map.get(logical_path.as_str()).copied().unwrap_or(0);
            log_msg(&format!("[UP {}/{}] {}\n", i + 1, total_up, logical_path));
            match upload_file(&agent, config, account_id, logical_path, &local_path, mtime_ms) {
                Ok(_) => up_ok += 1,
                Err(e) => {
                    failed += 1;
                    log_msg(&format!("SKIP UP {}: {}\n", logical_path, e));
                }
            }
        }
    }

    let mut dl_buf = vec![0u8; IO_BUF_SIZE];

    for (i, logical_path) in download_queue.iter().enumerate() {
        crate::keep_awake();
        if let Some(local_path) = resolve_local_path(&config.sync_dirs, logical_path) {
            log_msg(&format!("[DN {}/{}] {}\n", i + 1, total_down, logical_path));
            match download_file_in_place(
                &agent,
                config,
                account_id,
                logical_path,
                &local_path,
                &mut dl_buf,
            ) {
                Ok(_) => down_ok += 1,
                Err(e) => {
                    failed += 1;
                    log_msg(&format!("SKIP DN {}: {}\n", logical_path, e));
                }
            }
        }
    }

    Ok((up_ok, down_ok, failed, diff.server_time))
}

fn upload_file(
    agent: &ureq::Agent,
    config: &ClientConfig,
    account_id: &str,
    logical_path: &str,
    local_path: &Path,
    mtime_ms: u64,
) -> SyncResult<()> {
    let url = build_file_url(&config.server_url, account_id, logical_path)?;
    let file = File::open(local_path)?;
    agent
        .put(&url)
        .header("X-Device-Id", &config.device_id)
        .header("X-File-Mtime", &mtime_ms.to_string())
        .send(ureq::SendBody::from_owned_reader(file))?;
    Ok(())
}

fn download_file_in_place(
    agent: &ureq::Agent,
    config: &ClientConfig,
    account_id: &str,
    logical_path: &str,
    local_path: &Path,
    buf: &mut [u8],
) -> SyncResult<()> {
    if let Some(parent) = local_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let url = build_file_url(&config.server_url, account_id, logical_path)?;
    let resp = agent.get(&url).call()?;

    let mtime_ms: Option<u64> = resp
        .headers()
        .get("X-File-Mtime")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    let mut reader = resp.into_body().into_reader();
    {
        let mut out_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(local_path)?;

        loop {
            crate::keep_awake();
            let n = reader.read(buf)?;
            if n == 0 {
                break;
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.flush()?;
    }

    if let Some(ms) = mtime_ms {
        if ms > 0 {
            let target_time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms);
            if let Ok(f) = File::options().write(true).open(local_path) {
                let _ = f.set_modified(target_time);
            }
        }
    }

    Ok(())
}
