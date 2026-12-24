mod config;
mod log;
mod scanner;
mod sync;

use config::{load_or_init_config, load_state, save_state, LOG_FILE, STATE_DIR};
use log::log_msg;
use scanner::build_manifest;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sync::run_sync;
use vitasdk_sys::psp2::kernel::processmgr::sceKernelExitProcess;
use vitasdk_sys::psp2::net::net::{sceNetInit, SceNetInitParam};
use vitasdk_sys::psp2::net::netctl::sceNetCtlInit;
use vitasdk_sys::psp2::sysmodule::{sceSysmoduleLoadModule, SceSysmoduleModuleId};

fn main() {
    let _ = fs::create_dir_all(STATE_DIR);
    let _ = fs::write(LOG_FILE, "");

    let config = match load_or_init_config() {
        Ok(cfg) => cfg,
        Err(msg) => {
            log_msg(&format!("{}\n", msg));
            exit_after_delay(2);
            return;
        }
    };

    unsafe {
        init_vita_net();
    }

    log_msg(&format!(
        "Starting sync for '{}' -> {}\n",
        config.device_id, config.server_url
    ));

    let mut state = load_state();
    log_msg(&format!("Loaded last_sync_at: {}\n", state.last_sync_at));

    let scan_started_at = current_unix_ms();
    let manifest = build_manifest(&config.roots, &config.ignore, state.last_sync_at);
    log_msg(&format!("Total scanned files: {}\n", manifest.len()));

    match run_sync(&config, state.last_sync_at, &manifest) {
        Ok((up, down, server_time)) => {
            state.last_sync_at = if server_time > 0 {
                server_time
            } else {
                scan_started_at
            };
            let _ = save_state(&state);
            log_msg(&format!(
                "Done! Uploaded: {}, Downloaded: {}, Saved last_sync_at: {}\n",
                up, down, state.last_sync_at
            ));
        }
        Err(e) => {
            log_msg(&format!("Sync failed: {}\n", e));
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

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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
