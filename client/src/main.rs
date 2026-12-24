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

type DynError = Box<dyn std::error::Error>;
type SyncResult<T> = Result<T, DynError>;

const STATE_DIR: &str = "ux0:/data/vita-save-client";
const CONFIG_FILE: &str = "ux0:/data/vita-save-client/config.json";
const STATE_FILE: &str = "ux0:/data/vita-save-client/state.json";
const LOG_FILE: &str = "ux0:/data/vita-save-client/sync.log";

#[derive(Serialize, Deserialize, Clone)]
struct SyncRoot {
    prefix: String,
    path: String,
}

#[derive(Serialize, Deserialize)]
struct ClientConfig {
    server_url: String,
    api_token: String,
    device_id: String,
    #[serde(default = "default_roots")]
    roots: Vec<SyncRoot>,
}

fn default_roots() -> Vec<SyncRoot> {
    vec![
        SyncRoot {
            prefix: "vita-saves".into(),
            path: "ux0:/user/00/savedata".into(),
        },
        SyncRoot {
            prefix: "psp-saves".into(),
            path: "ux0:/pspemu/PSP/SAVEDATA".into(),
        },
        SyncRoot {
            prefix: "psp-states".into(),
            path: "ux0:/pspemu/PSP/SAVESTATE".into(),
        },
        SyncRoot {
            prefix: "retroarch-saves".into(),
            path: "ux0:/data/retroarch/savefiles".into(),
        },
        SyncRoot {
            prefix: "retroarch-states".into(),
            path: "ux0:/data/retroarch/savestates".into(),
        },
    ]
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            server_url: "http://192.168.1.100:3000".into(),
            api_token: "your-secret-token".into(),
            device_id: "change-me-device-id".into(),
            roots: default_roots(),
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct ClientState {
    last_sync_at: u64,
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
    let _ = fs::create_dir_all(STATE_DIR);

    let config = match load_or_init_config() {
        Ok(cfg) => cfg,
        Err(msg) => {
            let _ = fs::write(LOG_FILE, format!("{}\n", msg));
            exit_after_delay(2);
            return;
        }
    };

    unsafe {
        init_vita_net();
    }

    let _ = fs::write(
        LOG_FILE,
        format!(
            "Starting sync for '{}' -> {}\n",
            config.device_id, config.server_url
        ),
    );

    let mut state = load_state();
    let _ = append_log(&format!("Loaded last_sync_at: {}\n", state.last_sync_at));

    let scan_started_at = current_unix_ms();
    let manifest = build_manifest(&config.roots, state.last_sync_at);
    let _ = append_log(&format!("Scanned {} files\n", manifest.len()));

    match run_sync(&config, state.last_sync_at, &manifest) {
        Ok((up, down, server_time)) => {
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

    exit_after_delay(2);
}

fn exit_after_delay(secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
    unsafe {
        sceKernelExitProcess(0);
    }
}

fn load_or_init_config() -> Result<ClientConfig, String> {
    if !Path::new(CONFIG_FILE).exists() {
        let default_cfg = ClientConfig::default();
        if let Ok(json) = serde_json::to_string_pretty(&default_cfg) {
            let _ = fs::write(CONFIG_FILE, json);
        }
        return Err(format!(
            "Created template config at {}. Edit server_url, api_token, and device_id, then re-run.",
            CONFIG_FILE
        ));
    }

    let raw = fs::read_to_string(CONFIG_FILE)
        .map_err(|e| format!("Failed to read {}: {}", CONFIG_FILE, e))?;

    let mut cfg: ClientConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid JSON in {}: {}", CONFIG_FILE, e))?;

    cfg.server_url = cfg.server_url.trim_end_matches('/').to_string();

    if cfg.device_id.trim().is_empty() || cfg.device_id == "change-me-device-id" {
        return Err(format!(
            "Please set a unique device_id in {} before syncing.",
            CONFIG_FILE
        ));
    }

    Ok(cfg)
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

fn build_manifest(roots: &[SyncRoot], last_sync_at: u64) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for root_cfg in roots {
        let root = Path::new(&root_cfg.path);
        if root.exists() {
            let _ = scan_dir_recursive(root, root, &root_cfg.prefix, last_sync_at, &mut entries);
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

fn run_sync(
    config: &ClientConfig,
    last_sync_at: u64,
    manifest: &[FileEntry],
) -> SyncResult<(usize, usize, u64)> {
    let diff_url = format!("{}/api/sync/diff", config.server_url);
    let req_body = DiffRequest {
        device_id: config.device_id.clone(),
        last_sync_at,
        files: manifest.to_vec(),
    };

    let diff: DiffResponse = ureq::post(&diff_url)
        .set("Authorization", &format!("Bearer {}", config.api_token))
        .send_json(&req_body)?
        .into_json()?;

    for logical_path in &diff.to_upload {
        if let Some(local_path) = resolve_local_path(&config.roots, logical_path) {
            let _ = append_log(&format!("UP: {}\n", logical_path));
            upload_file(config, logical_path, &local_path)?;
        }
    }

    for logical_path in &diff.to_download {
        if let Some(local_path) = resolve_local_path(&config.roots, logical_path) {
            let _ = append_log(&format!("DOWN: {}\n", logical_path));
            download_file_in_place(config, logical_path, &local_path)?;
        }
    }

    Ok((diff.to_upload.len(), diff.to_download.len(), diff.server_time))
}

fn upload_file(config: &ClientConfig, logical_path: &str, local_path: &Path) -> SyncResult<()> {
    let url = format!("{}/api/files/{}", config.server_url, logical_path);
    let file = File::open(local_path)?;
    ureq::put(&url)
        .set("Authorization", &format!("Bearer {}", config.api_token))
        .set("X-Device-Id", &config.device_id)
        .send(file)?;
    Ok(())
}

fn download_file_in_place(
    config: &ClientConfig,
    logical_path: &str,
    local_path: &Path,
) -> SyncResult<()> {
    /*
    if let Some(parent) = local_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let url = format!("{}/api/files/{}", config.server_url, logical_path);
    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", config.api_token))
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
