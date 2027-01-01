use super::GameEntry;
use crate::config::ClientConfig;
use crate::scanner::is_ignored;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use url::Url;
use vitasdk_sys::{
    sceIoDclose, sceIoDopen, sceIoDread, SceIoDirent, SCE_S_IFDIR, SCE_S_IFMT,
};

#[derive(Deserialize)]
struct RemoteGameItem {
    prefix: String,
    name: String,
}

#[derive(Deserialize)]
struct RemoteGamesResponse {
    games: Vec<RemoteGameItem>,
}

fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let t: Vec<u8> = text.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn matches_dir_ignore(rel_path: &str, filename: &str, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pat| wildcard_match_ci(pat, filename) || wildcard_match_ci(pat, rel_path))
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

fn collect_files_recursive(
    base: &str,
    current: &str,
    prefix: &str,
    global_ignore: &[String],
    dir_ignore: &[String],
    merged: &mut BTreeMap<(String, String), GameEntry>,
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

        let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;
        let full_path = format!("{}/{}", current.trim_end_matches('/'), name);
        let rel_name = full_path
            .strip_prefix(base)
            .unwrap_or(name)
            .trim_start_matches('/')
            .to_string();
        let logical_check = format!("{}/{}", prefix, rel_name);

        if is_ignored(&logical_check, global_ignore) || is_ignored(name, global_ignore) {
            continue;
        }

        if is_dir {
            collect_files_recursive(base, &full_path, prefix, global_ignore, dir_ignore, merged);
        } else {
            if matches_dir_ignore(&rel_name, name, dir_ignore) {
                continue;
            }

            merged.insert(
                (prefix.to_string(), rel_name.clone()),
                GameEntry {
                    prefix: prefix.to_string(),
                    name: rel_name,
                    full_path,
                    is_dir: false,
                    is_local: true,
                    is_remote: false,
                },
            );
        }
    }

    unsafe { sceIoDclose(dfd) };
}

pub fn discover_merged_games(config: &ClientConfig, account_id: &str) -> Vec<GameEntry> {
    let mut merged: BTreeMap<(String, String), GameEntry> = BTreeMap::new();

    for (prefix, dir_cfg) in &config.game_dirs {
        let base = dir_cfg.path.trim_end_matches('/');

        if dir_cfg.files {
            collect_files_recursive(
                base,
                base,
                prefix,
                &config.ignore,
                &dir_cfg.ignore,
                &mut merged,
            );
            continue;
        }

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
            if name == "." || name == ".." {
                continue;
            }

            let is_dir = ((entry.d_stat.st_mode as u32) & SCE_S_IFMT) == SCE_S_IFDIR;
            if !is_dir {
                continue;
            }

            let logical_check = format!("{}/{}", prefix, name);
            if is_ignored(&logical_check, &config.ignore) || is_ignored(name, &config.ignore) {
                continue;
            }

            let full_path = format!("{}/{}", base, name);
            if !dir_has_files(&full_path) {
                continue;
            }

            merged.insert(
                (prefix.clone(), name.to_string()),
                GameEntry {
                    prefix: prefix.clone(),
                    name: name.to_string(),
                    full_path,
                    is_dir: true,
                    is_local: true,
                    is_remote: false,
                },
            );
        }
        unsafe { sceIoDclose(dfd) };
    }

    if let Ok(mut list_url) = Url::parse(&config.server_url) {
        if let Ok(mut segs) = list_url.path_segments_mut() {
            segs.extend(["api", account_id, "games"]);
        }
        let agent = ureq::Agent::new_with_defaults();
        if let Ok(resp) = agent.get(list_url.as_str()).call() {
            if let Ok(payload) = resp.into_body().read_json::<RemoteGamesResponse>() {
                for r in payload.games {
                    let logical_check = format!("{}/{}", r.prefix, r.name);
                    if is_ignored(&logical_check, &config.ignore) {
                        continue;
                    }

                    let key = (r.prefix.clone(), r.name.clone());
                    if let Some(existing) = merged.get_mut(&key) {
                        existing.is_remote = true;
                    } else if let Some(dir_cfg) = config.game_dirs.get(&r.prefix) {
                        let filename = r.name.rsplit('/').next().unwrap_or(&r.name);
                        if dir_cfg.files && matches_dir_ignore(&r.name, filename, &dir_cfg.ignore) {
                            continue;
                        }
                        let base = dir_cfg.path.trim_end_matches('/');
                        merged.insert(
                            key,
                            GameEntry {
                                prefix: r.prefix,
                                name: r.name.clone(),
                                full_path: format!("{}/{}", base, r.name),
                                is_dir: !dir_cfg.files,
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
