mod config;
mod log;
mod scanner;
mod sync;
mod ui;

use config::{load_or_init_config, load_state, save_state, LOG_FILE, STATE_DIR};
use log::log_msg;
use scanner::build_manifest;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sync::run_sync;
use ui::{init_ui, poll_action, set_last_sync, set_status, Action, AppStatus};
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
            init_ui("UNCONFIGURED", "NONE", "NEVER");
            set_status(AppStatus::Error(msg.clone()));
            log_msg(&format!("{}\nPress CIRCLE to exit.\n", msg));
            wait_for_exit();
            return;
        }
    };

    let mut state = load_state();
    let last_sync_label = if state.last_sync_at == 0 {
        "NEVER".to_string()
    } else {
        state.last_sync_at.to_string()
    };

    init_ui(&config.device_id, &config.server_url, &last_sync_label);
    log_msg("Initializing Vita network...\n");
    unsafe {
        init_vita_net();
    }
    log_msg("Ready! Press [X] to Sync, [TRIANGLE] for Full Scan, or [O] to Exit.\n");

    let mut prev_buttons: u32 = 0;

    loop {
        match poll_action(&mut prev_buttons) {
            Action::TriggerSync => {
                execute_sync(&config, &mut state, false);
            }
            Action::TriggerFullSync => {
                execute_sync(&config, &mut state, true);
            }
            Action::Exit => {
                break;
            }
            Action::None => {}
        }
        std::thread::sleep(Duration::from_millis(16));
    }

    unsafe {
        sceKernelExitProcess(0);
    }
}

fn execute_sync(config: &config::ClientConfig, state: &mut config::ClientState, force_full: bool) {
    set_status(AppStatus::Syncing);
    let since = if force_full { 0 } else { state.last_sync_at };
    log_msg(&format!(
        "\n--- Starting {} (since: {}) ---\n",
        if force_full { "FULL RESCAN" } else { "SYNC" },
        since
    ));

    let scan_started_at = current_unix_ms();
    let manifest = build_manifest(&config.roots, &config.ignore, since);
    log_msg(&format!("Total scanned files: {}\n", manifest.len()));

    match run_sync(config, since, &manifest) {
        Ok((up, down, server_time)) => {
            state.last_sync_at = if server_time > 0 {
                server_time
            } else {
                scan_started_at
            };
            let _ = save_state(state);
            set_last_sync(&state.last_sync_at.to_string());

            let summary = format!("DONE! UP: {} | DOWN: {}", up, down);
            set_status(AppStatus::Success(summary.clone()));
            log_msg(&format!("{}\n", summary));
        }
        Err(e) => {
            let err_str = format!("{}", e);
            set_status(AppStatus::Error(err_str.clone()));
            log_msg(&format!("SYNC FAILED: {}\n", err_str));
        }
    }
}

fn wait_for_exit() {
    let mut prev_buttons: u32 = 0;
    loop {
        if let Action::Exit = poll_action(&mut prev_buttons) {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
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
