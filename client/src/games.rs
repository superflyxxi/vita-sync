use crate::config::ClientConfig;
use crate::log::log_msg;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use url::Url;
use vitasdk_sys::{
    sceIoDclose, sceIoDopen, sceIoDread, SceIoDirent, SCE_S_IFDIR, SCE_S_IFMT,
};

const IO_BUF_SIZE: usize = 32 * 1024;

#[derive(Clone)]
pub struct GameEntry {
    pub prefix: String,
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub is_local: bool,
    pub is_remote: bool,
}

impl GameEntry {
    pub fn display_label(&self) -> String {
        let loc = match (self.is_local, self.is_remote) {
            (true, true) => "L+R",
            (true, false) => "L  ",
            (false, true) => "R  ",
            (false, false) => "   ",
        };
        format!("[{}] [{}] {}", loc, self.prefix, self.name)
    }
}

#[derive(Deserialize)]
struct RemoteGameItem {
    prefix: String,
    name: String,
    is_dir: bool,
}

#[derive(Deserialize)]
struct RemoteGamesResponse {
    games: Vec<RemoteGameItem>,
}

#[derive(Deserialize)]
struct GameFileList {
    files: Vec<String>,
}

fn dir_has_files(dir_path: &str) -> bool {
    let Ok(c_dir) = CString::new(dir_path) else {
        return false;
    };
    let dfd = unsafe { sceIoDopen(c_dir.as_ptr()) };
    if dfd < 0 {
        return false;
    }

    let mut found = false;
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
        let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;
        if !is_dir {
            found = true;
            break;
        }
        let child = format!("{}/{}", dir_path.trim_end_matches('/'), name);
        if dir_has_files(&child) {
            found = true;
            break;
        }
    }

    unsafe { sceIoDclose(dfd) };
    found
}

pub fn discover_merged_games(config: &ClientConfig, account_id: &str) -> Vec<GameEntry> {
    let mut merged: BTreeMap<(String, String), GameEntry> = BTreeMap::new();
    let skip_ids = ["VSYNC0001", "VITASHELL"];

    // 1. Scan local game_dirs (skipping empty directories)
    for (prefix, root_path) in &config.game_dirs {
        let base = root_path.trim_end_matches('/');
        let Ok(c_dir) = CString::new(base) else {
            continue;
        };
        let dfd = unsafe { sceIoDopen(c_dir.as_ptr()) };
        if dfd < 0 {
            continue;
        }

        loop {
            let mut entry: SceIoDirent = unsafe { std::mem::zeroed() };
            if unsafe { sceIoDread(dfd, &mut entry) } <= 0 {
                break;
            }
            let Ok(name) = unsafe { CStr::from_ptr(entry.d_name.as_ptr()) }.to_str() else {
                continue;
            };
            if name == "." || name == ".." || skip_ids.contains(&name) {
                continue;
            }

            let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;
            let full_path = format!("{}/{}", base, name);
            if is_dir && !dir_has_files(&full_path) {
                continue;
            }

            merged.insert(
                (prefix.clone(), name.to_string()),
                GameEntry {
                    prefix: prefix.clone(),
                    name: name.to_string(),
                    full_path,
                    is_dir,
                    is_local: true,
                    is_remote: false,
                },
            );
        }
        unsafe { sceIoDclose(dfd) };
    }

    // 2. Fetch remote games list from server and merge
    if let Ok(mut list_url) = Url::parse(&config.server_url) {
        if let Ok(mut segs) = list_url.path_segments_mut() {
            segs.extend(["api", account_id, "games"]);
        }
        let agent = ureq::Agent::new_with_defaults();
        if let Ok(resp) = agent.get(list_url.as_str()).call() {
            if let Ok(payload) = resp.into_body().read_json::<RemoteGamesResponse>() {
                for r in payload.games {
                    let key = (r.prefix.clone(), r.name.clone());
                    if let Some(existing) = merged.get_mut(&key) {
                        existing.is_remote = true;
                    } else if let Some(root_path) = config.game_dirs.get(&r.prefix) {
                        let base = root_path.trim_end_matches('/');
                        merged.insert(
                            key,
                            GameEntry {
                                prefix: r.prefix,
                                name: r.name.clone(),
                                full_path: format!("{}/{}", base, r.name),
                                is_dir: r.is_dir,
                                is_local: false,
                                is_remote: true,
                            },
                        );
                    }
                }
            }
        }
    }

    merged.into_values().collect()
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
    let logical_root = format!("{}/{}", game.prefix, game.name);

    if game.is_dir {
        collect_game_files(&game.full_path, &game.full_path, &logical_root, &mut files);
    } else {
        files.push((logical_root, game.full_path.clone()));
    }

    for (i, (logical, local)) in files.iter().enumerate() {
        crate::keep_awake();
        log_msg(&format!("[BAK {}/{}] {}\n", i + 1, files.len(), logical));
        let url = build_game_url(&config.server_url, account_id, logical)?;
        let file = File::open(local).map_err(|e| e.to_string())?;
        agent
            .put(&url)
            .header("X-Device-Id", &config.device_id)
            .send(ureq::SendBody::from_owned_reader(file))
            .map_err(|e| e.to_string())?;
    }

    Ok(files.len())
}

pub fn restore_single_game(
    config: &ClientConfig,
    account_id: &str,
    game: &GameEntry,
) -> Result<usize, String> {
    let agent = ureq::Agent::new_with_defaults();
    let mut list_url = Url::parse(&config.server_url).map_err(|e| e.to_string())?;
    list_url
        .path_segments_mut()
        .map_err(|_| "Invalid server URL".to_string())?
        .extend(["api", account_id, "games", "list", &game.prefix, &game.name]);

    let resp = agent
        .get(list_url.as_str())
        .call()
        .map_err(|e| e.to_string())?;
    let payload: GameFileList = resp.into_body().read_json().map_err(|e| e.to_string())?;

    if payload.files.is_empty() {
        return Err("No backup found on server for this game".into());
    }

    let mut buf = vec![0u8; IO_BUF_SIZE];
    let prefix_strip = format!("{}/{}/", game.prefix, game.name);

    for (i, logical) in payload.files.iter().enumerate() {
        crate::keep_awake();
        log_msg(&format!("[RST {}/{}] {}\n", i + 1, payload.files.len(), logical));

        let local_target = if game.is_dir {
            let rel = logical.strip_prefix(&prefix_strip).unwrap_or(&game.name);
            format!("{}/{}", game.full_path, rel)
        } else {
            game.full_path.clone()
        };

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
