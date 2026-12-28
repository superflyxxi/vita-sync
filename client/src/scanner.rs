use crate::log::log_msg;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::collections::BTreeMap;
use base64::{engine::general_purpose::STANDARD, Engine};
use vitasdk_sys::{
    sceIoDclose, sceIoDopen, sceIoDread, sceRtcGetTime64_t, SceDateTime, SceIoDirent,
    SCE_S_IFDIR, SCE_S_IFMT,
};

const IO_BUF_SIZE: usize = 32 * 1024;

#[derive(Serialize, Clone)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub mtime_ms: u64,
    pub modified_since_last_sync: bool,
}

pub fn is_ignored(logical_path: &str, ignore_list: &[String]) -> bool {
    for pattern in ignore_list {
        let p = pattern.trim().trim_matches('/');
        if p.is_empty() {
            continue;
        }
        if logical_path == p
            || logical_path.starts_with(&format!("{}/", p))
            || logical_path.split('/').any(|seg| seg == p)
        {
            return true;
        }
    }
    false
}

pub fn build_manifest(
    sync_dirs: &BTreeMap<String, String>,
    ignore_list: &[String],
    last_sync_at: u64,
) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for (prefix, main_dir) in sync_dirs {
        let before = entries.len();
        match scan_dir_recursive(
            main_dir,
            main_dir,
            prefix,
            ignore_list,
            last_sync_at,
            &mut entries,
        ) {
            Ok(_) => {
                let count = entries.len() - before;
                let hashed = entries[before..]
                    .iter()
                    .filter(|e| !e.sha256.is_empty())
                    .count();
                log_msg(&format!(
                    "OK {} -> {} files ({} hashed)\n",
                    prefix, count, hashed
                ));
            }
            Err(e) => log_msg(&format!(
                "SKIP {} ({}) -> {}\n",
                prefix, main_dir, e
            )),
        }
    }
    entries
}

fn scan_dir_recursive(
    base: &str,
    current: &str,
    prefix: &str,
    ignore_list: &[String],
    last_sync_at: u64,
    out: &mut Vec<FileEntry>,
) -> io::Result<()> {
    let c_dir = CString::new(current)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;

    let dfd = unsafe { sceIoDopen(c_dir.as_ptr()) };
    if dfd < 0 {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            format!("sceIoDopen failed ({:#x}) on {}", dfd, current),
        ));
    }

    loop {
        let mut entry: SceIoDirent = unsafe { std::mem::zeroed() };
        let res = unsafe { sceIoDread(dfd, &mut entry) };
        if res <= 0 {
            break;
        }

        let name_cstr = unsafe { CStr::from_ptr(entry.d_name.as_ptr()) };
        let name = match name_cstr.to_str() {
            Ok(s) if s != "." && s != ".." => s,
            _ => continue,
        };

        let child_path = format!("{}/{}", current.trim_end_matches('/'), name);
        let rel = child_path
            .strip_prefix(base.trim_end_matches('/'))
            .unwrap_or(&child_path)
            .trim_start_matches('/');
        let logical_path = format!("{}/{}", prefix, rel);

        if is_ignored(&logical_path, ignore_list) {
            continue;
        }

        let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;

        if is_dir {
            let _ = scan_dir_recursive(base, &child_path, prefix, ignore_list, last_sync_at, out);
        } else {
            crate::keep_awake();
            let size = entry.d_stat.st_size.max(0) as u64;
            let mtime_ms = sce_datetime_to_unix_ms(&entry.d_stat.st_mtime);
            let threshold = last_sync_at.saturating_sub(10_000);
            let modified_since_last_sync =
                last_sync_at == 0 || mtime_ms == 0 || mtime_ms > threshold;

            // Only read & SHA-256 hash files that were modified since last_sync_at
            let sha256 = if modified_since_last_sync {
                hash_file_sha256(Path::new(&child_path)).unwrap_or_default()
            } else {
                String::new()
            };

            out.push(FileEntry {
                path: logical_path,
                sha256,
                size,
                mtime_ms,
                modified_since_last_sync,
            });
        }
    }

    unsafe {
        sceIoDclose(dfd);
    }
    Ok(())
}

fn hash_file_sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_BUF_SIZE];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(STANDARD.encode(hasher.finalize()))
}

fn sce_datetime_to_unix_ms(dt: &SceDateTime) -> u64 {
    let mut unix_sec: u64 = 0;
    let res = unsafe { sceRtcGetTime64_t(dt as *const SceDateTime, &mut unix_sec) };
    if res >= 0 && unix_sec > 0 {
        unix_sec
            .saturating_mul(1000)
            .saturating_add((dt.microsecond / 1000) as u64)
    } else {
        0
    }
}
