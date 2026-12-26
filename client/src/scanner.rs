use crate::config::SyncRoot;
use crate::log::log_msg;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use vitasdk_sys::psp2::io::dirent::{sceIoDclose, sceIoDopen, sceIoDread};
use vitasdk_sys::psp2common::kernel::iofilemgr::{
    SceIoAccessMode::{SCE_S_IFDIR, SCE_S_IFMT},
    SceIoDirent,
};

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

pub fn build_manifest(roots: &[SyncRoot], ignore_list: &[String], last_sync_at: u64) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for root_cfg in roots {
        let before = entries.len();
        match scan_dir_recursive(
            &root_cfg.path,
            &root_cfg.path,
            &root_cfg.prefix,
            ignore_list,
            last_sync_at,
            &mut entries,
        ) {
            Ok(_) => log_msg(&format!(
                "OK root: {} ({}) -> {} files\n",
                root_cfg.prefix,
                root_cfg.path,
                entries.len() - before
            )),
            Err(e) => log_msg(&format!(
                "SKIP root: {} ({}) -> {}\n",
                root_cfg.prefix, root_cfg.path, e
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
            log_msg(&format!("IGNORED: {}\n", logical_path));
            continue;
        }

        let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;

        if is_dir {
            let _ = scan_dir_recursive(base, &child_path, prefix, ignore_list, last_sync_at, out);
        } else {
            crate::keep_awake();
            let size = entry.d_stat.st_size.max(0) as u64;

            if let Ok(hash) = hash_file_sha256(Path::new(&child_path)) {
                out.push(FileEntry {
                    path: logical_path,
                    sha256: hash,
                    size,
                    mtime_ms: 0,
                    modified_since_last_sync: last_sync_at == 0 || true,
                });
            }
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
