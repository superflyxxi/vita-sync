mod config_tab;
mod draw;
mod games_tab;
mod sync_tab;

use crate::config::ClientConfig;
use crate::games::GameEntry;
use crate::ime::open_system_keyboard;
use draw::{
    draw_text, fill_rect, BG_COLOR, HEADER_BG, MAX_COLS, MAX_LOGS, SCREEN_H, SCREEN_STRIDE,
    SCREEN_W, TAB_ACTIVE, TEXT_MUTED, TEXT_WHITE,
};
use std::collections::VecDeque;
use std::ffi::{c_void, CString};
use std::sync::Mutex;
use vitasdk_sys::{
    sceCtrlPeekBufferPositive, sceKernelAllocMemBlock, sceKernelGetMemBlockBase, SceCtrlData,
    SCE_CTRL_CIRCLE, SCE_CTRL_LTRIGGER, SCE_CTRL_RTRIGGER,
    SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW,
};

pub type PendingEdit = (usize, String, String, u32);

static UI_STATE: Mutex<Option<UiState>> = Mutex::new(None);

#[derive(Clone, PartialEq)]
pub enum AppStatus {
    Idle,
    Syncing,
    Success(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Sync,
    Games,
    Config,
}

pub struct UiState {
    pub fb_ptrs: [*mut u32; 2],
    pub active_idx: usize,
    pub tab: Tab,
    pub config_cursor: usize,
    pub games_cursor: usize,
    pub games: Vec<GameEntry>,
    pub device_id: String,
    pub account_id: String,
    pub server_url: String,
    pub ignore_list: Vec<String>,
    pub last_sync_str: String,
    pub status: AppStatus,
    pub logs: VecDeque<String>,
}

unsafe impl Send for UiState {}

pub enum Action {
    None,
    TriggerSync,
    TriggerFullSync,
    RefreshGames,
    BackupGame(GameEntry),
    RestoreGame(GameEntry),
    BackupAllGames(Vec<GameEntry>),
    SaveConfig(ClientConfig),
    Exit,
}

pub fn init_ui(cfg: &ClientConfig, account_id: &str, last_sync_str: &str) {
    let new_ui = unsafe { UiState::new(cfg, account_id, last_sync_str) };
    if let Ok(mut guard) = UI_STATE.lock() {
        *guard = new_ui;
    }
}

pub fn set_games_list(games: Vec<GameEntry>) {
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            ui.games = games;
            if ui.games_cursor >= ui.games.len() {
                ui.games_cursor = ui.games.len().saturating_sub(1);
            }
            ui.redraw();
        }
    }
}

pub fn refresh_screen() {
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            ui.redraw();
        }
    }
}

pub fn set_status(status: AppStatus) {
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            ui.status = status;
            ui.redraw();
        }
    }
}

pub fn set_last_sync(last_sync_str: &str) {
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            ui.last_sync_str = last_sync_str.to_string();
            ui.redraw();
        }
    }
}

pub fn ui_log(msg: &str) {
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            ui.push_log(msg);
        }
    }
}

pub fn poll_action(prev_buttons: &mut u32, cfg: &mut ClientConfig) -> Action {
    let mut pad: SceCtrlData = unsafe { std::mem::zeroed() };
    unsafe {
        sceCtrlPeekBufferPositive(0, &mut pad, 1);
    }
    let pressed = pad.buttons & !(*prev_buttons);
    *prev_buttons = pad.buttons;

    if pressed == 0 {
        return Action::None;
    }

    let mut pending_edit: Option<PendingEdit> = None;
    let mut action = Action::None;

    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            if (pressed & SCE_CTRL_LTRIGGER) != 0 {
                ui.tab = match ui.tab {
                    Tab::Sync => Tab::Config,
                    Tab::Games => Tab::Sync,
                    Tab::Config => Tab::Games,
                };
                if ui.tab == Tab::Games && ui.games.is_empty() {
                    action = Action::RefreshGames;
                }
                ui.redraw();
                return action;
            }
            if (pressed & SCE_CTRL_RTRIGGER) != 0 {
                ui.tab = match ui.tab {
                    Tab::Sync => Tab::Games,
                    Tab::Games => Tab::Config,
                    Tab::Config => Tab::Sync,
                };
                if ui.tab == Tab::Games && ui.games.is_empty() {
                    action = Action::RefreshGames;
                }
                ui.redraw();
                return action;
            }
            if (pressed & SCE_CTRL_CIRCLE) != 0 {
                return Action::Exit;
            }

            action = match ui.tab {
                Tab::Sync => sync_tab::handle_input(pressed),
                Tab::Games => games_tab::handle_input(ui, pressed),
                Tab::Config => config_tab::handle_input(ui, pressed, cfg, &mut pending_edit),
            };
            ui.redraw();
        }
    }

    if let Some((cursor, title, initial, max_len)) = pending_edit {
        if let Some(val) = open_system_keyboard(&title, &initial, max_len) {
            let trimmed = val.trim().to_string();
            let mut changed = false;

            match cursor {
                0 if !trimmed.is_empty() => {
                    cfg.device_id = trimmed;
                    changed = true;
                }
                1 if !trimmed.is_empty() => {
                    cfg.server_url = trimmed.trim_end_matches('/').to_string();
                    changed = true;
                }
                2 if !trimmed.is_empty() && !cfg.ignore.contains(&trimmed) => {
                    cfg.ignore.push(trimmed);
                    changed = true;
                }
                _ => {}
            }

            if changed {
                if let Ok(mut guard) = UI_STATE.lock() {
                    if let Some(ui) = guard.as_mut() {
                        ui.sync_from_config(cfg);
                        ui.redraw();
                    }
                }
                return Action::SaveConfig(cfg.clone());
            }
        }
    }

    action
}

impl UiState {
    unsafe fn new(cfg: &ClientConfig, account_id: &str, last_sync_str: &str) -> Option<Self> {
        let single_fb_size = (SCREEN_STRIDE * SCREEN_H * 4 + 0x3ffff) & !0x3ffff;

        let name0 = CString::new("vita_sync_fb0").ok()?;
        let uid0 = sceKernelAllocMemBlock(
            name0.as_ptr(),
            SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW,
            single_fb_size as u32,
            std::ptr::null_mut(),
        );
        let name1 = CString::new("vita_sync_fb1").ok()?;
        let uid1 = sceKernelAllocMemBlock(
            name1.as_ptr(),
            SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW,
            single_fb_size as u32,
            std::ptr::null_mut(),
        );
        if uid0 < 0 || uid1 < 0 {
            return None;
        }

        let mut base0: *mut c_void = std::ptr::null_mut();
        let mut base1: *mut c_void = std::ptr::null_mut();
        if sceKernelGetMemBlockBase(uid0, &mut base0) < 0 || base0.is_null() {
            return None;
        }
        if sceKernelGetMemBlockBase(uid1, &mut base1) < 0 || base1.is_null() {
            return None;
        }

        let fb0 = base0 as *mut u32;
        let fb1 = base1 as *mut u32;
        crate::gxm::init_gxm(fb0, fb1, single_fb_size);

        let mut ui = Self {
            fb_ptrs: [fb0, fb1],
            active_idx: 0,
            tab: Tab::Sync,
            config_cursor: 0,
            games_cursor: 0,
            games: Vec::new(),
            device_id: cfg.device_id.clone(),
            account_id: account_id.to_string(),
            server_url: cfg.server_url.clone(),
            ignore_list: cfg.ignore.clone(),
            last_sync_str: last_sync_str.to_string(),
            status: AppStatus::Idle,
            logs: VecDeque::with_capacity(MAX_LOGS),
        };
        ui.redraw();
        Some(ui)
    }

    pub fn sync_from_config(&mut self, cfg: &ClientConfig) {
        self.device_id = cfg.device_id.clone();
        self.server_url = cfg.server_url.clone();
        self.ignore_list = cfg.ignore.clone();
    }

    pub fn push_log(&mut self, text: &str) {
        for raw in text.lines() {
            let trimmed = if raw.len() > MAX_COLS {
                format!("{}...", &raw[..MAX_COLS - 3])
            } else {
                raw.to_string()
            };
            if self.logs.len() >= MAX_LOGS {
                self.logs.pop_front();
            }
            self.logs.push_back(trimmed);
        }
        self.redraw();
    }

    pub fn redraw(&mut self) {
        let target_idx = 1 - self.active_idx;
        let buf = self.fb_ptrs[target_idx];
        if buf.is_null() {
            return;
        }
        unsafe {
            fill_rect(buf, 0, 0, SCREEN_W, SCREEN_H, BG_COLOR);

            fill_rect(buf, 0, 0, SCREEN_W, 52, HEADER_BG);
            let sync_bg = if self.tab == Tab::Sync { TAB_ACTIVE } else { HEADER_BG };
            let games_bg = if self.tab == Tab::Games { TAB_ACTIVE } else { HEADER_BG };
            let cfg_bg = if self.tab == Tab::Config { TAB_ACTIVE } else { HEADER_BG };

            fill_rect(buf, 12, 8, 146, 36, sync_bg);
            fill_rect(buf, 164, 8, 104, 36, games_bg);
            fill_rect(buf, 274, 8, 176, 36, cfg_bg);

            draw_text(buf, 20, 18, "[L]SYNC", TEXT_WHITE);
            draw_text(buf, 176, 18, "GAMES", TEXT_WHITE);
            draw_text(buf, 282, 18, "[R]CONFIG", TEXT_WHITE);

            let id_label = format!("{}|{}", self.device_id, self.account_id);
            draw_text(buf, 462, 18, &id_label, TEXT_MUTED);

            match self.tab {
                Tab::Sync => sync_tab::draw(self, buf),
                Tab::Games => games_tab::draw(self, buf),
                Tab::Config => config_tab::draw(self, buf),
            }

            crate::gxm::swap_gxm_frame(self.active_idx, target_idx);
            self.active_idx = target_idx;
        }
    }
}
