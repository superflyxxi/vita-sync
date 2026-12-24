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

const SCREEN_W: usize = 960;
const SCREEN_H: usize = 544;
const SCREEN_STRIDE: usize = 960;
const MAX_LOGS: usize = 20;
const MAX_COLS: usize = 56;

// ABGR Color Palette
const BG_COLOR: u32 = 0xFF1E1A16;
const HEADER_BG: u32 = 0xFF332922;
const BTN_ACTIVE: u32 = 0xFF8C5A2B;
const BTN_DISABLED: u32 = 0xFF2B2623;
const TEXT_WHITE: u32 = 0xFFF2F2F2;
const TEXT_MUTED: u32 = 0xFFA09890;
const TEXT_ACCENT: u32 = 0xFF5CE68A;

static UI_STATE: Mutex<Option<UiState>> = Mutex::new(None);

#[derive(Clone, PartialEq)]
pub enum AppStatus {
    Idle,
    Syncing,
    Success(String),
    Error(String),
}

struct UiState {
    fb_ptrs: [*mut u32; 2],
    active_idx: usize,
    device_id: String,
    server_url: String,
    last_sync_str: String,
    status: AppStatus,
    logs: VecDeque<String>,
}

unsafe impl Send for UiState {}

impl UiState {
    unsafe fn new(device_id: &str, server_url: &str, last_sync_str: &str) -> Option<Self> {
        let single_fb_size = (SCREEN_STRIDE * SCREEN_H * 4 + 0x3ffff) & !0x3ffff;
        let total_size = single_fb_size * 2;
        let name = CString::new("vita_sync_fb").ok()?;
        let uid = sceKernelAllocMemBlock(
            name.as_ptr(),
            SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW,
            total_size as u32,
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
            device_id: device_id.to_string(),
            server_url: server_url.to_string(),
            last_sync_str: last_sync_str.to_string(),
            status: AppStatus::Idle,
            logs: VecDeque::with_capacity(MAX_LOGS),
        };
        ui.redraw();
        Some(ui)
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
        let target_ptr = self.fb_ptrs[target_idx];
        if target_ptr.is_null() {
            return;
        }
        unsafe {
            // 1. Draw the entire frame into the off-screen back buffer
            self.fill_rect(0, 0, SCREEN_W, SCREEN_H, BG_COLOR);

            self.fill_rect(0, 0, SCREEN_W, 56, HEADER_BG);
            self.draw_text(20, 12, "VITA SAVE SYNC", TEXT_WHITE);
            self.draw_text(
                20,
                34,
                &format!("DEVICE: {} | {}", self.device_id, self.server_url),
                TEXT_MUTED,
            );

            let is_busy = self.status == AppStatus::Syncing;
            let btn_color = if is_busy { BTN_DISABLED } else { BTN_ACTIVE };
            self.fill_rect(20, 72, 280, 42, btn_color);
            let btn_label = if is_busy {
                "  SYNCING..."
            } else {
                "[X] SYNC NOW"
            };
            self.draw_text(32, 85, btn_label, TEXT_WHITE);

            self.draw_text(320, 76, "[TRIANGLE] FULL RESCAN", TEXT_MUTED);
            self.draw_text(320, 98, "[CIRCLE] EXIT", TEXT_MUTED);

            let (status_text, status_color) = match &self.status {
                AppStatus::Idle => (
                    format!("STATUS: READY (LAST SYNC: {})", self.last_sync_str),
                    TEXT_MUTED,
                ),
                AppStatus::Syncing => ("STATUS: SYNCING IN PROGRESS...".to_string(), TEXT_ACCENT),
                AppStatus::Success(msg) => (format!("STATUS: {}", msg), TEXT_ACCENT),
                AppStatus::Error(err) => (format!("ERROR: {}", err), 0xFF5555FF),
            };
            self.draw_text(20, 128, &status_text, status_color);

            self.fill_rect(20, 154, SCREEN_W - 40, 2, HEADER_BG);

            for (i, line) in self.logs.iter().enumerate() {
                let y = 168 + i * 18;
                self.draw_text(20, y, line, TEXT_WHITE);
            }

            // 2. Wait for VBlank and swap the completed back buffer to the display
            sceDisplayWaitVblankStart();
            let fb = SceDisplayFrameBuf {
                size: std::mem::size_of::<SceDisplayFrameBuf>() as u32,
                base: target_ptr as *mut c_void,
                pitch: SCREEN_STRIDE as u32,
                pixelformat: SceDisplayPixelFormat::SCE_DISPLAY_PIXELFORMAT_A8B8G8R8,
                width: SCREEN_W as u32,
                height: SCREEN_H as u32,
            };
            sceDisplaySetFrameBuf(&fb, SceDisplaySetBufSync::SCE_DISPLAY_SETBUF_NEXTFRAME);
            self.active_idx = target_idx;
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


pub fn init_ui(device_id: &str, server_url: &str, last_sync_str: &str) {
    unsafe {
        if let Ok(mut guard) = UI_STATE.lock() {
            *guard = UiState::new(device_id, server_url, last_sync_str);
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

pub enum Action {
    None,
    TriggerSync,
    TriggerFullSync,
    Exit,
}

/// Polls controller with simple edge-detection so holding a button doesn't re-trigger
pub fn poll_action(prev_buttons: &mut u32) -> Action {
    let mut pad: SceCtrlData = unsafe { std::mem::zeroed() };
    unsafe {
        sceCtrlPeekBufferPositive(0, &mut pad, 1);
    }
    let newly_pressed = pad.buttons & !(*prev_buttons);
    *prev_buttons = pad.buttons;

    if (newly_pressed & SceCtrlButtons::SCE_CTRL_CROSS) != 0 {
        Action::TriggerSync
    } else if (newly_pressed & SceCtrlButtons::SCE_CTRL_TRIANGLE) != 0 {
        Action::TriggerFullSync
    } else if (newly_pressed & SceCtrlButtons::SCE_CTRL_CIRCLE) != 0 {
        Action::Exit
    } else {
        Action::None
    }
}

fn glyph_8x8(ch: u8) -> [u8; 8] {
    match ch.to_ascii_uppercase() {
        b'A' => [0x18, 0x3C, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        b'B' => [0x3E, 0x66, 0x66, 0x3E, 0x66, 0x66, 0x3E, 0x00],
        b'C' => [0x3C, 0x66, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00],
        b'D' => [0x1E, 0x36, 0x66, 0x66, 0x66, 0x36, 0x1E, 0x00],
        b'E' => [0x7E, 0x06, 0x06, 0x3E, 0x06, 0x06, 0x7E, 0x00],
        b'F' => [0x7E, 0x06, 0x06, 0x3E, 0x06, 0x06, 0x06, 0x00],
        b'G' => [0x3C, 0x66, 0x06, 0x76, 0x66, 0x66, 0x3C, 0x00],
        b'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        b'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'J' => [0x78, 0x30, 0x30, 0x30, 0x30, 0x36, 0x1C, 0x00],
        b'K' => [0x66, 0x36, 0x1E, 0x0E, 0x1E, 0x36, 0x66, 0x00],
        b'L' => [0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x7E, 0x00],
        b'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        b'N' => [0x66, 0x6E, 0x7E, 0x76, 0x66, 0x66, 0x66, 0x00],
        b'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'P' => [0x3E, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x06, 0x00],
        b'Q' => [0x3C, 0x66, 0x66, 0x66, 0x6E, 0x3C, 0x70, 0x00],
        b'R' => [0x3E, 0x66, 0x66, 0x3E, 0x1E, 0x36, 0x66, 0x00],
        b'S' => [0x3C, 0x66, 0x06, 0x3C, 0x60, 0x66, 0x3C, 0x00],
        b'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        b'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        b'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        b'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        b'Z' => [0x7E, 0x60, 0x30, 0x18, 0x0C, 0x06, 0x7E, 0x00],
        b'0' => [0x3C, 0x66, 0x76, 0x6E, 0x66, 0x66, 0x3C, 0x00],
        b'1' => [0x18, 0x1E, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        b'2' => [0x3C, 0x66, 0x60, 0x38, 0x0C, 0x06, 0x7E, 0x00],
        b'3' => [0x3C, 0x66, 0x60, 0x38, 0x60, 0x66, 0x3C, 0x00],
        b'4' => [0x30, 0x38, 0x3C, 0x36, 0x7E, 0x30, 0x30, 0x00],
        b'5' => [0x7E, 0x06, 0x3E, 0x60, 0x60, 0x66, 0x3C, 0x00],
        b'6' => [0x38, 0x0C, 0x06, 0x3E, 0x66, 0x66, 0x3C, 0x00],
        b'7' => [0x7E, 0x66, 0x30, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        b'9' => [0x3C, 0x66, 0x66, 0x7C, 0x60, 0x30, 0x1C, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x0C],
        b':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        b'-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00],
        b'/' => [0x60, 0x30, 0x18, 0x0C, 0x06, 0x03, 0x01, 0x00],
        b'[' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        b']' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        b'(' => [0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00],
        b')' => [0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00],
        b'=' => [0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00],
        b'>' => [0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00],
        b'!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b' ' => [0x00; 8],
        _ => [0x7E, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7E, 0x00],
    }
}

