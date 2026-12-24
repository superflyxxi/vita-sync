use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vitasdk_sys::psp2::kernel::processmgr::sceKernelExitProcess;
use vitasdk_sys::psp2::net::net::{sceNetInit, SceNetInitParam};
use vitasdk_sys::psp2::net::netctl::sceNetCtlInit;
use vitasdk_sys::psp2::sysmodule::{sceSysmoduleLoadModule, SceSysmoduleModuleId};

const SERVER_URL: &str = "http://192.168.1.10:3000";
const API_TOKEN: &str = "your-secret-token";
const DEVICE_ID: &str = "vita-oled"; // Change to "vita-tv" on your PS Vita TV

const STATE_DIR: &str = "ux0:data/vita-save-client";
const STATE_FILE: &str = "ux0:data/vita-save-client/state.json";
const LOG_FILE: &str = "ux0:data/vita-save-client/sync.log";

// Logical prefix -> PS Vita ux0 path
const SYNC_ROOTS: &[(&str, &str)] = &[
    ("vita", "ux0:user/00/savedata"),
    ("psp", "ux0:pspemu/PSP/SAVEDATA"),
    ("psp-states", "ux0:pspemu/PSP/SAVESTATE"),
    ("retroarch-saves", "ux0:data/retroarch/savefiles"),
    ("retroarch-states", "ux0:data/retroarch/savestates"),
];

#[derive(Serialize, Deserialize, Default)]
struct ClientState {
    last_sync_at: u64, // Unix epoch in milliseconds
}

#[derive(Serialize, Clone)]
struct FileEntry {
    path: String,
    sha256: String,
    size: u64,
    mtime_ms: u64,
    modified_since_last_sync: bool,
}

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

fn main() {
    unsafe {
        init_vita_net();
    }

    let _ = fs::create_dir_all(STATE_DIR);
    let _ = fs::write(
        LOG_FILE,
        format!("Starting sync for {}\n", DEVICE_ID),
    );

    let mut state = load_state();
    let _ = append_log(&format!("Loaded last_sync_at: {}\n", state.last_sync_at));

    let scan_started_at = current_unix_ms();
    let manifest = build_manifest(state.last_sync_at);
    let _ = append_log(&format!("Scanned {} files\n", manifest.len()));

    match run_sync(state.last_sync_at, &manifest) {
        Ok((up, down, server_time)) => {
            // Save the authoritative timestamp after a clean sync completes
            state.last_sync_at = if server_time > 0 {
                server_time
            } else {
                scan_started_at
            };
            let _ = save_state(&state);

            let msg = format!(
                "Done! Uploaded: {}, Downloaded: {}, Saved last_sync_at: {}\n",
                up, down, state.last_sync_at
            );
            let _ = append_log(&msg);
        }
        Err(e) => {
            let msg = format!("Sync failed (keeping previous last_sync_at): {}\n", e);
            let _ = append_log(&msg);
        }
    }

    std::thread::sleep(Duration::from_secs(2));
    unsafe {
        sceKernelExitProcess(0);
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn load_state() -> ClientState {
    fs::read_to_string(STATE_FILE)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(state: &ClientState) -> io::Result<()> {
    let json = serde_json::to_string_pretty(state)?;
    fs::write(STATE_FILE, json)
}

fn append_log(msg: &str) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(LOG_FILE)?;
    f.write_all(msg.as_bytes())
}

unsafe fn init_vita_net() {
    sceSysmoduleLoadModule(SceSysmoduleModuleId::SCE_SYSMODULE_NET);
    let layout = std::alloc::Layout::from_size_align(1024 * 1024, 64).unwrap();
    let mem = std::alloc::alloc(layout);
    let mut net_init_param = SceNetInitParam {
        memory: mem as *mut _,
        size: 1024 * 1024,
        flags: 0,
    };
    sceNetInit(&mut net_init_param);
    sceNetCtlInit();
}

fn build_manifest(last_sync_at: u64) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for (prefix, root_str) in SYNC_ROOTS {
        let root = Path::new(root_str);
        if root.exists() {
            let _ = scan_dir_recursive(root, root, prefix, last_sync_at, &mut entries);
        }
    }
    entries
}

fn scan_dir_recursive(
    base: &Path,
    current: &Path,
    prefix: &str,
    last_sync_at: u64,
    out: &mut Vec<FileEntry>,
) -> io::Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;

        if meta.is_dir() {
            scan_dir_recursive(base, &path, prefix, last_sync_at, out)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(base).unwrap_or(&path);
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let logical_path = format!("{}/{}", prefix, rel_str);

            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);

            // Flag if file mtime is newer than our last scan (or if this is the very first sync)
            let modified_since_last_sync = last_sync_at == 0 || mtime_ms > last_sync_at;

            if let Ok(hash) = hash_file_sha256(&path) {
                out.push(FileEntry {
                    path: logical_path,
                    sha256: hash,
                    size: meta.len(),
                    mtime_ms,
                    modified_since_last_sync,
                });
            }
        }
    }
    Ok(())
}

fn hash_file_sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn resolve_local_path(logical_path: &str) -> Option<PathBuf> {
    let (prefix, rel) = logical_path.split_once('/')?;
    for (p, root) in SYNC_ROOTS {
        if *p == prefix {
            return Some(PathBuf::from(format!("{}/{}", root, rel)));
        }
    }
    None
}

fn run_sync(
    last_sync_at: u64,
    manifest: &[FileEntry],
) -> Result<(usize, usize, u64), Box<dyn std::error::Error>> {
    let diff_url = format!("{}/api/sync/diff", SERVER_URL);
    let req_body = DiffRequest {
        device_id: DEVICE_ID.to_string(),
        last_sync_at,
        files: manifest.to_vec(),
    };

    let diff: DiffResponse = ureq::post(&diff_url)
        .set("Authorization", &format!("Bearer {}", API_TOKEN))
        .send_json(&req_body)?
        .into_json()?;

    for logical_path in &diff.to_upload {
        if let Some(local_path) = resolve_local_path(logical_path) {
            let _ = append_log(&format!("UP: {}\n", logical_path));
            upload_file(logical_path, &local_path)?;
        }
    }

    for logical_path in &diff.to_download {
        if let Some(local_path) = resolve_local_path(logical_path) {
            let _ = append_log(&format!("DOWN: {}\n", logical_path));
            download_file_in_place(logical_path, &local_path)?;
        }
    }

    Ok((diff.to_upload.len(), diff.to_download.len(), diff.server_time))
}

fn upload_file(logical_path: &str, local_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!("{}/api/files/{}", SERVER_URL, logical_path);
    let file = File::open(local_path)?;
    ureq::put(&url)
        .set("Authorization", &format!("Bearer {}", API_TOKEN))
        .set("X-Device-Id", DEVICE_ID)
        .send(file)?;
    Ok(())
}

fn download_file_in_place(
    logical_path: &str,
    local_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    /*
    if let Some(parent) = local_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let url = format!("{}/api/files/{}", SERVER_URL, logical_path);
    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", API_TOKEN))
        .call()?;

    let mut reader = resp.into_reader();
    let mut out_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(local_path)?;

    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out_file.write_all(&buf[..n])?;
    }
    out_file.flush()?;
    */
    Ok(())
}
