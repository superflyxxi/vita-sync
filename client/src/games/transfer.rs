use super::GameEntry;
use crate::config::ClientConfig;
use crate::log::log_msg;
use serde::Deserialize;
use std::ffi::{CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use url::Url;
use vitasdk_sys::{
    sceCtrlPeekBufferPositive, sceIoDclose, sceIoDopen, sceIoDread, SceCtrlData, SceIoDirent,
    SCE_CTRL_CIRCLE, SCE_S_IFDIR, SCE_S_IFMT,
};

const IO_BUF_SIZE: usize = 32 * 1024;

#[derive(Deserialize)]
struct GameFileList {
    files: Vec<String>,
}

fn is_abort_pressed() -> bool {
    let mut pad: SceCtrlData = unsafe { std::mem::zeroed() };
    unsafe {
        sceCtrlPeekBufferPositive(0, &mut pad, 1);
    }
    (pad.buttons & SCE_CTRL_CIRCLE) != 0
}

fn build_game_url(server_url: &str, account_id: &str, logical_path: &str) -> Result<String, String> {
    let mut url = Url::parse(server_url).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Invalid server URL".to_string())?
        .extend(["api", account_id, "games", "files"])
        .extend(logical_path.split('/'));
    Ok(url.into())
}

fn collect_game_files(
    base: &str,
    current: &str,
    logical_prefix: &str,
    out: &mut Vec<(String, String)>,
) {
    let Ok(c_dir) = CString::new(current) else {
        return;
    };
    let dfd = unsafe { sceIoDopen(c_dir.as_ptr()) };
    if dfd < 0 {
        return;
    }

    loop {
        let mut entry: SceIoDirent = unsafe { std::mem::zeroed() };
        if unsafe { sceIoDread(dfd, &mut entry) } <= 0 {
            break;
        }
        let Ok(name) = unsafe { CStr::from_ptr(entry.d_name.as_ptr()) }.to_str() else {
            continue;
        };
        if name == "." || name == ".." {
            continue;
        }
        let child = format!("{}/{}", current.trim_end_matches('/'), name);
        let rel = child.strip_prefix(base).unwrap_or(&child).trim_start_matches('/');
        let logical = format!("{}/{}", logical_prefix, rel);
        let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;
        if is_dir {
            collect_game_files(base, &child, logical_prefix, out);
        } else {
            out.push((logical, child));
        }
    }
    unsafe { sceIoDclose(dfd) };
}

struct AbortableReader<R> {
    inner: R,
}

impl<R: Read> Read for AbortableReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if is_abort_pressed() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Aborted by user",
            ));
        }
        self.inner.read(buf)
    }
}

pub fn backup_single_game(
    agent: &ureq::Agent,
    config: &ClientConfig,
    account_id: &str,
    game: &GameEntry,
) -> Result<usize, String> {
    if !game.is_local {
        return Err("Game is only on remote server".into());
    }

    let mut files = Vec::new();
    for (sub_key, local_root) in &game.locations {
        let logical_root = format!("{}/{}/{}", game.prefix, sub_key, game.name);
        if game.is_dir {
            collect_game_files(local_root, local_root, &logical_root, &mut files);
        } else if Path::new(local_root).exists() {
            files.push((logical_root, local_root.clone()));
        }
    }

    for (i, (logical, local)) in files.iter().enumerate() {
        if is_abort_pressed() {
            return Err("Aborted by user".into());
        }
        log_msg(&format!("[BAK {}/{}] {}\n", i + 1, files.len(), logical));
        let url = build_game_url(&config.server_url, account_id, logical)?;
        let file = File::open(local).map_err(|e| e.to_string())?;
        let reader = AbortableReader { inner: file };
        agent
            .put(&url)
            .header("X-Device-Id", &config.device_id)
            .send(ureq::SendBody::from_owned_reader(reader))
            .map_err(|e| {
                if is_abort_pressed() || e.to_string().contains("Aborted by user") {
                    "Aborted by user".to_string()
                } else {
                    e.to_string()
                }
            })?;
    }

    Ok(files.len())
}

pub fn restore_single_game(
    config: &ClientConfig,
    account_id: &str,
    game: &GameEntry,
) -> Result<usize, String> {
    let dir_cfg = config
        .game_dirs
        .get(&game.prefix)
        .ok_or_else(|| format!("Unknown game_dirs prefix: {}", game.prefix))?;

    let agent = ureq::Agent::new_with_defaults();
    let mut list_url = Url::parse(&config.server_url).map_err(|e| e.to_string())?;
    list_url
        .path_segments_mut()
        .map_err(|_| "Invalid server URL".to_string())?
        .extend(["api", account_id, "games", "list", &game.prefix])
        .extend(game.name.split('/'));

    let resp = agent
        .get(list_url.as_str())
        .call()
        .map_err(|e| e.to_string())?;
    let payload: GameFileList = resp.into_body().read_json().map_err(|e| e.to_string())?;

    if payload.files.is_empty() {
        return Err("No backup found on server for this game".into());
    }

    let mut buf = vec![0u8; IO_BUF_SIZE];
    let prefix_head = format!("{}/", game.prefix);

    for (i, logical) in payload.files.iter().enumerate() {
        crate::keep_awake();
        if is_abort_pressed() {
            return Err("Aborted by user".into());
        }
        log_msg(&format!("[RST {}/{}] {}\n", i + 1, payload.files.len(), logical));

        // Expected logical format: "<prefix>/<sub_key>/<rel_path>"
        let after_prefix = logical
            .strip_prefix(&prefix_head)
            .ok_or_else(|| format!("Unexpected path: {}", logical))?;
        let (sub_key, rel_path) = after_prefix
            .split_once('/')
            .ok_or_else(|| format!("Missing sub_key in path: {}", logical))?;

        let root_path = dir_cfg
            .paths
            .get(sub_key)
            .ok_or_else(|| format!("No local path configured for {}.{}", game.prefix, sub_key))?;

        let local_target = format!("{}/{}", root_path.trim_end_matches('/'), rel_path);

        if let Some(parent) = Path::new(&local_target).parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let dl_url = build_game_url(&config.server_url, account_id, logical)?;
        let file_resp = agent.get(&dl_url).call().map_err(|e| e.to_string())?;
        let mut reader = file_resp.into_body().into_reader();
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&local_target)
            .map_err(|e| e.to_string())?;

        loop {
            if is_abort_pressed() {
                return Err("Aborted by user".into());
            }
            crate::keep_awake();
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
    }

    Ok(payload.files.len())
}
