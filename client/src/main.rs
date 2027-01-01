mod config;
mod font;
mod gxm;
mod ime;
mod log;
mod scanner;
mod sync;
mod ui;

use config::{
    load_or_init_config, load_state, save_config, save_state, ClientConfig, LOG_FILE, STATE_DIR,
};
use log::log_msg;
use scanner::build_manifest;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sync::run_sync;
use ui::{init_ui, poll_action, set_last_sync, set_status, Action, AppStatus};
use vitasdk_sys::{
    sceAppUtilInit, sceKernelExitProcess, sceKernelPowerTick, sceNetCtlInit, sceNetInit,
    sceSysmoduleLoadModule, SceAppUtilBootParam, SceAppUtilInitParam, SceNetInitParam,
    SCE_KERNEL_POWER_TICK_DEFAULT, SCE_SYSMODULE_NET,
};

#[no_mangle]
pub static _newlib_heap_size_user: u32 = 16 * 1024 * 1024;
#[used]
#[link_section = ".rodata.pad"]
static SEGMENT_PAD: [u8; 2560] = [0xAA; 2560];

pub fn keep_awake() {
    unsafe {
        sceKernelPowerTick(SCE_KERNEL_POWER_TICK_DEFAULT);
    }
}

fn main() {
    let _ = fs::create_dir_all(STATE_DIR);
    let _ = fs::write(LOG_FILE, "");

    let mut config = match load_or_init_config() {
        Ok(cfg) => cfg,
        Err(_) => ClientConfig::default(),
    };

    let mut state = load_state();
    let last_sync_label = if state.last_sync_at == 0 {
        "NEVER".to_string()
    } else {
        state.last_sync_at.to_string()
    };

    unsafe {
        init_vita_modules();
    }
    let account_id = config::get_vita_account_id();
    init_ui(&config, &account_id, &last_sync_label);
    log_msg(&format!("Account ID: {}\n", account_id));

    if config.device_id != "change-me-device-id" {
        execute_sync(&config, &account_id, &mut state, false);
    } else {
        set_status(AppStatus::Error("PRESS [R] TO CONFIGURE DEVICE ID".into()));
    }

    let mut prev_buttons: u32 = 0;

    loop {
        match poll_action(&mut prev_buttons, &mut config) {
            Action::TriggerSync => {
                execute_sync(&config, &account_id, &mut state, false);
            }
            Action::TriggerFullSync => {
                execute_sync(&config, &account_id, &mut state, true);
            }
            Action::SaveConfig(updated) => {
                if let Err(e) = save_config(&updated) {
                    set_status(AppStatus::Error(format!("SAVE FAILED: {}", e)));
                } else {
                    set_status(AppStatus::Success("CONFIG SAVED!".into()));
                    log_msg("Saved config.json to ux0:/data/vita-sync/\n");
                }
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

fn execute_sync(config: &ClientConfig, account_id: &str, state: &mut config::ClientState, force_full: bool) {
    set_status(AppStatus::Syncing);
    let since = if force_full { 0 } else { state.last_sync_at };
    log_msg(&format!(
        "\n--- Starting {} (since: {}) ---\n",
        if force_full { "FULL RESCAN" } else { "SYNC" },
        since
    ));

    let scan_started_at = current_unix_ms();
    let manifest = build_manifest(&config.sync_dirs, &config.ignore, since);
    log_msg(&format!("Total scanned files: {}\n", manifest.len()));

    match run_sync(config, account_id, since, &manifest) {
        Ok((up, down, failed, server_time)) => {
            if failed == 0 {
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
            } else {
                let summary = format!("PARTIAL: UP {} | DN {} | SKIP {}", up, down, failed);
                set_status(AppStatus::Error(summary.clone()));
                log_msg(&format!("{} (last_sync_at not updated)\n", summary));
            }
        }
        Err(e) => {
            let err_str = format!("{}", e);
            set_status(AppStatus::Error(err_str.clone()));
            log_msg(&format!("SYNC FAILED: {}\n", err_str));
        }
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

unsafe fn init_vita_modules() {
    let mut init_param: SceAppUtilInitParam = std::mem::zeroed();
    let mut boot_param: SceAppUtilBootParam = std::mem::zeroed();
    let _ = sceAppUtilInit(&mut init_param, &mut boot_param);

    sceSysmoduleLoadModule(SCE_SYSMODULE_NET);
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
