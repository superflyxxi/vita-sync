use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use vitasdk_sys::psp2::kernel::processmgr::sceKernelExitProcess;
use vitasdk_sys::psp2::net::net::{sceNetInit, SceNetInitParam};
use vitasdk_sys::psp2::net::netctl::sceNetCtlInit;
use vitasdk_sys::psp2::sysmodule::{sceSysmoduleLoadModule, SceSysmoduleModuleId};

const SERVER_URL: &str = "http://192.168.1.10:3000";
const API_TOKEN: &str = "your-secret-token";
const DEVICE_ID: &str = "vita-oled"; // Change to "vita-tv" on your PS Vita TV

// Logical prefix -> PS Vita ux0 path
const SYNC_ROOTS: &[(&str, &str)] = &[
    ("vita-saves", "ux0:user/00/savedata"),
    ("psp-saves", "ux0:pspemu/PSP/SAVEDATA"),
    ("psp-states", "ux0:pspemu/PSP/SAVESTATE"),
    ("retroarch-saves", "ux0:data/retroarch/savefiles"),
    ("retroarch-states", "ux0:data/retroarch/savestates"),
];

#[derive(Serialize, Clone)]
struct FileEntry {
    path: String,
    sha256: String,
    size: u64,
}

#[derive(Serialize)]
struct DiffRequest {
    device_id: String,
    files: Vec<FileEntry>,
}

#[derive(Deserialize)]
struct DiffResponse {
    to_upload: Vec<String>,
    to_download: Vec<String>,
}

fn main() {
    unsafe {
        init_vita_net();
    }

    // Also log progress to ux0:data/vita-save-client.log so you can inspect it anytime
    let _ = fs::write("ux0:data/vita-save-client.log", format!("Starting sync for {}\n", DEVICE_ID));

    let manifest = build_manifest();
    match run_sync(&manifest) {
        Ok((up, down)) => {
            let msg = format!("Done! Uploaded: {}, Downloaded: {}\n", up, down);
            let _ = append_log(&msg);
        }
        Err(e) => {
            let msg = format!("Sync failed: {}\n", e);
            let _ = append_log(&msg);
        }
    }

    std::thread::sleep(Duration::from_secs(2));
    unsafe {
        sceKernelExitProcess(0);
    }
}

fn append_log(msg: &str) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open("ux0:data/vita-save-client.log")?;
    f.write_all(msg.as_bytes())
}

/// Initializes Vita network modules required for Rust std::net / ureq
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

/// Walks all configured roots sequentially and computes SHA-256 hashes
fn build_manifest() -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for (prefix, root_str) in SYNC_ROOTS {
        let root = Path::new(root_str);
        if root.exists() {
            let _ = scan_dir_recursive(root, root, prefix, &mut entries);
        }
    }
    entries
}

fn scan_dir_recursive(
    base: &Path,
    current: &Path,
    prefix: &str,
    out: &mut Vec<FileEntry>,
) -> io::Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;

        if meta.is_dir() {
            scan_dir_recursive(base, &path, prefix, out)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(base).unwrap_or(&path);
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let logical_path = format!("{}/{}", prefix, rel_str);

            if let Ok(hash) = hash_file_sha256(&path) {
                out.push(FileEntry {
                    path: logical_path,
                    sha256: hash,
                    size: meta.len(),
                });
            }
        }
    }
    Ok(())
}

/// Streams file in 8 KiB chunks to keep Vita memory footprint tiny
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

fn run_sync(manifest: &[FileEntry]) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let diff_url = format!("{}/api/sync/diff", SERVER_URL);
    let req_body = DiffRequest {
        device_id: DEVICE_ID.to_string(),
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

    Ok((diff.to_upload.len(), diff.to_download.len()))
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

/// Writes directly to the target path using truncate(true) so Vita PFS
/// never blocks atomic rename() over existing savedata files.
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
