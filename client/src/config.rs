use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;
use vitasdk_sys::psp2::registrymgr::sceRegMgrGetKeyBin;

pub const STATE_DIR: &str = "ux0:/data/vita-sync";
pub const CONFIG_FILE: &str = "ux0:/data/vita-sync/config.json";
pub const STATE_FILE: &str = "ux0:/data/vita-sync/state.json";
pub const LOG_FILE: &str = "ux0:/data/vita-sync/sync.log";

#[derive(Serialize, Deserialize, Clone)]
pub struct SyncRoot {
    pub prefix: String,
    pub path: String,
}

#[derive(Serialize, Deserialize)]
pub struct ClientConfig {
    pub server_url: String,
    pub device_id: String,
    #[serde(default = "default_roots")]
    pub roots: Vec<SyncRoot>,
    #[serde(default = "default_ignore")]
    pub ignore: Vec<String>,
}

pub fn default_roots() -> Vec<SyncRoot> {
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
        SyncRoot {
            prefix: "retroflow-collections".into(),
            path: "ux0:/data/RetroFlow/COLLECTIONS".into(),
        },
        SyncRoot {
            prefix: "retroflow-covers".into(),
            path: "ux0:/data/RetroFlow/COVERS".into(),
        },
        SyncRoot {
            prefix: "retroflow-backgrounds".into(),
            path: "ux0:/data/RetroFlow/BACKGROUNDS".into(),
        },
    ]
}

pub fn default_ignore() -> Vec<String> {
    vec!["VITASHELL".into(), "VSYNC0001".into(), "ADRBUBMAN".into(), "AUTOPLUG2".into(), "RETROVITA".into(), "SKGB4TF1X".into()]
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            server_url: "http://192.168.1.100:3000".into(),
            device_id: "change-me-device-id".into(),
            roots: default_roots(),
            ignore: default_ignore(),
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct ClientState {
    pub last_sync_at: u64,
}

pub fn load_or_init_config() -> Result<ClientConfig, String> {
    if !Path::new(CONFIG_FILE).exists() {
        let default_cfg = ClientConfig::default();
        if let Ok(json) = serde_json::to_string_pretty(&default_cfg) {
            let _ = fs::write(CONFIG_FILE, json);
        }
        return Err(format!(
            "Created template at {}. Edit it and re-run.",
            CONFIG_FILE
        ));
    }

    let raw = fs::read_to_string(CONFIG_FILE)
        .map_err(|e| format!("Failed to read config: {}", e))?;
    let mut cfg: ClientConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid JSON in config: {}", e))?;

    cfg.server_url = cfg.server_url.trim_end_matches('/').to_string();
    if cfg.device_id.trim().is_empty() || cfg.device_id == "change-me-device-id" {
        return Err("Set device_id in config.json first.".into());
    }
    Ok(cfg)
}

pub fn save_config(cfg: &ClientConfig) -> io::Result<()> {
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(CONFIG_FILE, json)
}

pub fn load_state() -> ClientState {
    fs::read_to_string(STATE_FILE)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_state(state: &ClientState) -> io::Result<()> {
    fs::write(STATE_FILE, serde_json::to_string_pretty(state)?)
}

pub fn get_vita_account_id() -> String {
    let mut aid: u64 = 0;
    let category = b"/CONFIG/NP\0";
    let name = b"account_id\0";

    let res = unsafe {
        sceRegMgrGetKeyBin(
            category.as_ptr() as *const _,
            name.as_ptr() as *const _,
            &mut aid as *mut u64 as *mut _,
            std::mem::size_of::<u64>() as i32,
        )
    };

    if res >= 0 && aid != 0 {
        format!("{:016x}", aid)
    } else {
        "default".to_string()
    }
}
