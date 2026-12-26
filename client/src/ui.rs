use crate::config::ClientConfig;
use std::collections::VecDeque;
use std::ffi::{c_void, CString};
use std::sync::Mutex;
use vitasdk_sys::psp2::ctrl::{sceCtrlPeekBufferPositive, SceCtrlButtons, SceCtrlData};
use vitasdk_sys::psp2::display::{
    sceDisplaySetFrameBuf, sceDisplayWaitVblankStart, SceDisplayFrameBuf,
    SceDisplayPixelFormat, SceDisplaySetBufSync,
};
use vitasdk_sys::psp2::kernel::sysmem::{sceKernelAllocMemBlock, sceKernelGetMemBlockBase};
use vitasdk_sys::psp2common::kernel::sysmem::SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW;
use crate::font::glyph_8x8;

const SCREEN_W: usize = 960;
const SCREEN_H: usize = 544;
const SCREEN_STRIDE: usize = 960;
const MAX_LOGS: usize = 20;
const MAX_COLS: usize = 56;

const BG_COLOR: u32 = 0xFF1E1A16;
const HEADER_BG: u32 = 0xFF332922;
const TAB_ACTIVE: u32 = 0xFF8C5A2B;
const ROW_SELECTED: u32 = 0xFF4A3B30;
const KEY_BG: u32 = 0xFF2D2723;
const KEY_SEL: u32 = 0xFF8C5A2B;
const TEXT_WHITE: u32 = 0xFFF2F2F2;
const TEXT_MUTED: u32 = 0xFFA09890;
const TEXT_ACCENT: u32 = 0xFF5CE68A;

const OSK_ROWS: &[&[&str]] = &[
    &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "_"],
    &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", ":", "/"],
    &["a", "s", "d", "f", "g", "h", "j", "k", "l", ".", ",", "@"],
    &["z", "x", "c", "v", "b", "n", "m", "!", "?", "BKSP", "CLEAR", "DONE"],
];

static UI_STATE: Mutex<Option<UiState>> = Mutex::new(None);

#[derive(Clone, PartialEq)]
pub enum AppStatus {
    Idle,
    Syncing,
    Success(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Sync,
    Config,
}

#[derive(Clone, Copy, PartialEq)]
enum EditTarget {
    DeviceId,
    ServerUrl,
    ApiToken,
    AddIgnore,
}

struct OskEditor {
    target: EditTarget,
    title: String,
    buffer: String,
    row: usize,
    col: usize,
}

struct UiState {
    fb_ptrs: [*mut u32; 2],
    active_idx: usize,
    tab: Tab,
    config_cursor: usize,
    osk: Option<OskEditor>,
    device_id: String,
    server_url: String,
    api_token: String,
    ignore_list: Vec<String>,
    last_sync_str: String,
    status: AppStatus,
    logs: VecDeque<String>,
}

unsafe impl Send for UiState {}

pub enum Action {
    None,
    TriggerSync,
    TriggerFullSync,
    SaveConfig(ClientConfig),
    Exit,
}

pub fn init_ui(cfg: &ClientConfig, last_sync_str: &str) {
    unsafe {
        if let Ok(mut guard) = UI_STATE.lock() {
            *guard = UiState::new(cfg, last_sync_str);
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

    let mut action = Action::None;
    if let Ok(mut guard) = UI_STATE.lock() {
        if let Some(ui) = guard.as_mut() {
            action = ui.handle_input(pressed, cfg);
            ui.redraw();
        }
    }
    action
}

impl UiState {
    unsafe fn new(cfg: &ClientConfig, last_sync_str: &str) -> Option<Self> {
        let single_fb_size = (SCREEN_STRIDE * SCREEN_H * 4 + 0x3ffff) & !0x3ffff;
        let name = CString::new("vita_sync_fb").ok()?;
        let uid = sceKernelAllocMemBlock(
            name.as_ptr(),
            SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW,
            (single_fb_size * 2) as u32,
            std::ptr::null_mut(),
        );
        if uid < 0 {
            return None;
        }
        let mut base: *mut c_void = std::ptr::null_mut();
        if sceKernelGetMemBlockBase(uid, &mut base) < 0 || base.is_null() {
            return None;
        }

        let fb0 = base as *mut u32;
        let fb1 = (base as *mut u8).add(single_fb_size) as *mut u32;

        let mut ui = Self {
            fb_ptrs: [fb0, fb1],
            active_idx: 0,
            tab: Tab::Sync,
            config_cursor: 0,
            osk: None,
            device_id: cfg.device_id.clone(),
            server_url: cfg.server_url.clone(),
            api_token: cfg.api_token.clone(),
            ignore_list: cfg.ignore.clone(),
            last_sync_str: last_sync_str.to_string(),
            status: AppStatus::Idle,
            logs: VecDeque::with_capacity(MAX_LOGS),
        };
        ui.redraw();
        Some(ui)
    }

    fn handle_input(&mut self, pressed: u32, cfg: &mut ClientConfig) -> Action {
        let is_btn = |b: u32| (pressed & b) != 0;

        // 1. If On-Screen Keyboard is open, route D-pad & face buttons to it
        if let Some(mut osk) = self.osk.take() {
            if is_btn(SceCtrlButtons::SCE_CTRL_UP) && osk.row > 0 {
                osk.row -= 1;
            } else if is_btn(SceCtrlButtons::SCE_CTRL_DOWN) && osk.row + 1 < OSK_ROWS.len() {
                osk.row += 1;
            } else if is_btn(SceCtrlButtons::SCE_CTRL_LEFT) && osk.col > 0 {
                osk.col -= 1;
            } else if is_btn(SceCtrlButtons::SCE_CTRL_RIGHT) && osk.col + 1 < OSK_ROWS[osk.row].len() {
                osk.col += 1;
            } else if is_btn(SceCtrlButtons::SCE_CTRL_SQUARE) {
                osk.buffer.pop();
            } else if is_btn(SceCtrlButtons::SCE_CTRL_CIRCLE) {
                // Cancel edit without saving
                return Action::None;
            } else if is_btn(SceCtrlButtons::SCE_CTRL_CROSS) {
                let key = OSK_ROWS[osk.row][osk.col];
                match key {
                    "BKSP" => {
                        osk.buffer.pop();
                    }
                    "CLEAR" => {
                        osk.buffer.clear();
                    }
                    "DONE" => {
                        let val = osk.buffer.trim().to_string();
                        match osk.target {
                            EditTarget::DeviceId if !val.is_empty() => cfg.device_id = val,
                            EditTarget::ServerUrl if !val.is_empty() => {
                                cfg.server_url = val.trim_end_matches('/').to_string();
                            }
                            EditTarget::ApiToken if !val.is_empty() => cfg.api_token = val,
                            EditTarget::AddIgnore if !val.is_empty() => {
                                if !cfg.ignore.contains(&val) {
                                    cfg.ignore.push(val);
                                }
                            }
                            _ => {}
                        }
                        self.sync_from_config(cfg);
                        return Action::SaveConfig(ClientConfig {
                            server_url: cfg.server_url.clone(),
                            api_token: cfg.api_token.clone(),
                            device_id: cfg.device_id.clone(),
                            roots: cfg.roots.clone(),
                            ignore: cfg.ignore.clone(),
                        });
                    }
                    ch => osk.buffer.push_str(ch),
                }
            }
            self.osk = Some(osk);
            return Action::None;
        }

        // 2. Global L / R tab switching
        if is_btn(SceCtrlButtons::SCE_CTRL_LTRIGGER) {
            self.tab = Tab::Sync;
            return Action::None;
        }
        if is_btn(SceCtrlButtons::SCE_CTRL_RTRIGGER) {
            self.tab = Tab::Config;
            return Action::None;
        }
        if is_btn(SceCtrlButtons::SCE_CTRL_CIRCLE) {
            return Action::Exit;
        }

        // 3. Per-Tab Controls
        match self.tab {
            Tab::Sync => {
                if is_btn(SceCtrlButtons::SCE_CTRL_CROSS) {
                    return Action::TriggerSync;
                }
                if is_btn(SceCtrlButtons::SCE_CTRL_TRIANGLE) {
                    return Action::TriggerFullSync;
                }
            }
            Tab::Config => {
                // Items: 0=DeviceId, 1=ServerUrl, 2=ApiToken, 3=AddIgnore, 4..=Existing Ignores
                let total_items = 4 + cfg.ignore.len();
                if is_btn(SceCtrlButtons::SCE_CTRL_UP) && self.config_cursor > 0 {
                    self.config_cursor -= 1;
                } else if is_btn(SceCtrlButtons::SCE_CTRL_DOWN) && self.config_cursor + 1 < total_items {
                    self.config_cursor += 1;
                } else if is_btn(SceCtrlButtons::SCE_CTRL_CROSS) {
                    match self.config_cursor {
                        0 => self.osk = Some(OskEditor {
                            target: EditTarget::DeviceId,
                            title: "EDIT DEVICE ID".into(),
                            buffer: cfg.device_id.clone(),
                            row: 1,
                            col: 0,
                        }),
                        1 => self.osk = Some(OskEditor {
                            target: EditTarget::ServerUrl,
                            title: "EDIT SERVER URL".into(),
                            buffer: cfg.server_url.clone(),
                            row: 1,
                            col: 0,
                        }),
                        2 => self.osk = Some(OskEditor {
                            target: EditTarget::ApiToken,
                            title: "EDIT API TOKEN".into(),
                            buffer: cfg.api_token.clone(),
                            row: 1,
                            col: 0,
                        }),
                        3 => self.osk = Some(OskEditor {
                            target: EditTarget::AddIgnore,
                            title: "ADD IGNORE PATTERN".into(),
                            buffer: String::new(),
                            row: 1,
                            col: 0,
                        }),
                        _ => {}
                    }
                } else if is_btn(SceCtrlButtons::SCE_CTRL_TRIANGLE) && self.config_cursor >= 4 {
                    let idx = self.config_cursor - 4;
                    if idx < cfg.ignore.len() {
                        cfg.ignore.remove(idx);
                        if self.config_cursor >= 4 + cfg.ignore.len() && self.config_cursor > 0 {
                            self.config_cursor -= 1;
                        }
                        self.sync_from_config(cfg);
                        return Action::SaveConfig(ClientConfig {
                            server_url: cfg.server_url.clone(),
                            api_token: cfg.api_token.clone(),
                            device_id: cfg.device_id.clone(),
                            roots: cfg.roots.clone(),
                            ignore: cfg.ignore.clone(),
                        });
                    }
                }
            }
        }
        Action::None
    }

    fn sync_from_config(&mut self, cfg: &ClientConfig) {
        self.device_id = cfg.device_id.clone();
        self.server_url = cfg.server_url.clone();
        self.api_token = cfg.api_token.clone();
        self.ignore_list = cfg.ignore.clone();
    }

    fn back_buf(&self) -> *mut u32 {
        self.fb_ptrs[1 - self.active_idx]
    }

    fn push_log(&mut self, text: &str) {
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

    fn redraw(&mut self) {
        let target_idx = 1 - self.active_idx;
        if self.fb_ptrs[target_idx].is_null() {
            return;
        }
        unsafe {
            self.fill_rect(0, 0, SCREEN_W, SCREEN_H, BG_COLOR);

            // Top Tab Bar
            self.fill_rect(0, 0, SCREEN_W, 52, HEADER_BG);
            let sync_bg = if self.tab == Tab::Sync { TAB_ACTIVE } else { HEADER_BG };
            let cfg_bg = if self.tab == Tab::Config { TAB_ACTIVE } else { HEADER_BG };
            self.fill_rect(16, 8, 220, 36, sync_bg);
            self.fill_rect(248, 8, 240, 36, cfg_bg);
            self.draw_text(28, 18, "[L] SYNC", TEXT_WHITE);
            self.draw_text(260, 18, "[R] CONFIG", TEXT_WHITE);
            self.draw_text(540, 18, &format!("DEV: {}", self.device_id), TEXT_MUTED);

            if let Some(osk) = &self.osk {
                self.draw_osk(osk);
            } else {
                match self.tab {
                    Tab::Sync => self.draw_sync_tab(),
                    Tab::Config => self.draw_config_tab(),
                }
            }

            sceDisplayWaitVblankStart();
            let fb = SceDisplayFrameBuf {
                size: std::mem::size_of::<SceDisplayFrameBuf>() as u32,
                base: self.fb_ptrs[target_idx] as *mut c_void,
                pitch: SCREEN_STRIDE as u32,
                pixelformat: SceDisplayPixelFormat::SCE_DISPLAY_PIXELFORMAT_A8B8G8R8,
                width: SCREEN_W as u32,
                height: SCREEN_H as u32,
            };
            sceDisplaySetFrameBuf(&fb, SceDisplaySetBufSync::SCE_DISPLAY_SETBUF_NEXTFRAME);
            self.active_idx = target_idx;
        }
    }

    unsafe fn draw_sync_tab(&self) {
        let is_busy = self.status == AppStatus::Syncing;
        let btn_color = if is_busy { KEY_BG } else { TAB_ACTIVE };
        self.fill_rect(20, 68, 280, 42, btn_color);
        self.draw_text(
            32,
            81,
            if is_busy { "  SYNCING..." } else { "[X] SYNC NOW" },
            TEXT_WHITE,
        );

        self.draw_text(320, 72, "[TRIANGLE] FULL RESCAN", TEXT_MUTED);
        self.draw_text(320, 94, "[CIRCLE] EXIT", TEXT_MUTED);

        let (status_text, status_color) = match &self.status {
            AppStatus::Idle => (format!("READY (LAST: {})", self.last_sync_str), TEXT_MUTED),
            AppStatus::Syncing => ("SYNCING IN PROGRESS...".into(), TEXT_ACCENT),
            AppStatus::Success(msg) => (msg.clone(), TEXT_ACCENT),
            AppStatus::Error(err) => (format!("ERROR: {}", err), 0xFF5555FF),
        };
        self.draw_text(20, 124, &status_text, status_color);
        self.fill_rect(20, 150, SCREEN_W - 40, 2, HEADER_BG);

        for (i, line) in self.logs.iter().enumerate() {
            self.draw_text(20, 164 + i * 18, line, TEXT_WHITE);
        }
    }

    unsafe fn draw_config_tab(&self) {
        self.draw_text(
            20,
            66,
            "[X] EDIT / ADD   [TRIANGLE] DELETE IGNORE   [O] EXIT",
            TEXT_MUTED,
        );

        let masked_tok = if self.api_token.len() > 4 {
            format!("{}****", &self.api_token[..4])
        } else {
            "****".into()
        };

        let rows = [
            format!("DEVICE ID : {}", self.device_id),
            format!("SERVER URL: {}", self.server_url),
            format!("API TOKEN : {}", masked_tok),
            "+ ADD IGNORE PATTERN...".to_string(),
        ];

        for (i, label) in rows.iter().enumerate() {
            let y = 100 + i * 32;
            if self.config_cursor == i {
                self.fill_rect(16, y - 4, SCREEN_W - 32, 26, ROW_SELECTED);
            }
            let color = if i == 3 { TEXT_ACCENT } else { TEXT_WHITE };
            self.draw_text(24, y, label, color);
        }

        self.draw_text(20, 240, "IGNORED PATHS:", TEXT_MUTED);
        for (idx, pat) in self.ignore_list.iter().take(9).enumerate() {
            let row_idx = 4 + idx;
            let y = 268 + idx * 28;
            if self.config_cursor == row_idx {
                self.fill_rect(16, y - 4, SCREEN_W - 32, 24, ROW_SELECTED);
            }
            self.draw_text(36, y, &format!("- {}", pat), TEXT_WHITE);
        }
    }

    unsafe fn draw_osk(&self, osk: &OskEditor) {
        self.draw_text(24, 72, &osk.title, TEXT_ACCENT);
        self.fill_rect(20, 102, SCREEN_W - 40, 38, HEADER_BG);
        self.draw_text(30, 113, &format!("{}_", osk.buffer), TEXT_WHITE);
        self.draw_text(
            24,
            152,
            "[D-PAD] MOVE   [X] SELECT   [SQUARE] BKSP   [O] CANCEL",
            TEXT_MUTED,
        );

        for (r, keys) in OSK_ROWS.iter().enumerate() {
            for (c, &key) in keys.iter().enumerate() {
                let x = 20 + c * 77;
                let y = 190 + r * 64;
                let bg = if r == osk.row && c == osk.col {
                    KEY_SEL
                } else {
                    KEY_BG
                };
                self.fill_rect(x, y, 72, 52, bg);
                self.draw_text(x + 6, y + 18, key, TEXT_WHITE);
            }
        }
    }

    unsafe fn fill_rect(&self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let ptr = self.back_buf();
        for py in y..(y + h).min(SCREEN_H) {
            let row_start = py * SCREEN_STRIDE + x;
            let row_end = (py * SCREEN_STRIDE + x + w).min(SCREEN_STRIDE * SCREEN_H);
            if row_start < row_end {
                std::slice::from_raw_parts_mut(ptr.add(row_start), row_end - row_start)
                    .fill(color);
            }
        }
    }

    unsafe fn draw_text(&self, x0: usize, y0: usize, text: &str, color: u32) {
        let ptr = self.back_buf();
        for (col, ch) in text.bytes().enumerate() {
            let cx = x0 + col * 16;
            if cx + 16 >= SCREEN_W {
                break;
            }
            let glyph = glyph_8x8(ch);
            for (gy, bits) in glyph.iter().enumerate() {
                for gx in 0..8 {
                    if (bits >> gx) & 1 != 0 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                let px = cx + gx * 2 + dx;
                                let py = y0 + gy * 2 + dy;
                                if px < SCREEN_W && py < SCREEN_H {
                                    *ptr.add(py * SCREEN_STRIDE + px) = color;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
