use super::draw::{draw_text, fill_rect, ROW_SELECTED, SCREEN_W, TEXT_ACCENT, TEXT_MUTED, TEXT_WHITE};
use super::{Action, PendingEdit, UiState};
use crate::config::ClientConfig;
use vitasdk_sys::{SCE_CTRL_CROSS, SCE_CTRL_DOWN, SCE_CTRL_TRIANGLE, SCE_CTRL_UP};

pub fn handle_input(
    ui: &mut UiState,
    pressed: u32,
    cfg: &mut ClientConfig,
    pending_edit: &mut Option<PendingEdit>,
) -> Action {
    let is_btn = |b: u32| (pressed & b) != 0;
    let total_items = 3 + cfg.ignore.len();

    if is_btn(SCE_CTRL_UP) && ui.config_cursor > 0 {
        ui.config_cursor -= 1;
    } else if is_btn(SCE_CTRL_DOWN) && ui.config_cursor + 1 < total_items {
        ui.config_cursor += 1;
    } else if is_btn(SCE_CTRL_CROSS) {
        *pending_edit = match ui.config_cursor {
            0 => Some((0, "Device ID".into(), cfg.device_id.clone(), 64)),
            1 => Some((1, "Server URL".into(), cfg.server_url.clone(), 128)),
            2 => Some((2, "Add Ignore Pattern".into(), String::new(), 128)),
            _ => None,
        };
    } else if is_btn(SCE_CTRL_TRIANGLE) && ui.config_cursor >= 3 {
        let idx = ui.config_cursor - 3;
        if idx < cfg.ignore.len() {
            cfg.ignore.remove(idx);
            if ui.config_cursor >= 3 + cfg.ignore.len() && ui.config_cursor > 0 {
                ui.config_cursor -= 1;
            }
            ui.sync_from_config(cfg);
            return Action::SaveConfig(cfg.clone());
        }
    }
    Action::None
}

pub unsafe fn draw(ui: &UiState, buf: *mut u32) {
    draw_text(
        buf,
        20,
        66,
        "[X] EDIT / ADD   [TRIANGLE] DELETE IGNORE   [O] EXIT",
        TEXT_MUTED,
    );

    let rows = [
        format!("DEVICE ID : {}", ui.device_id),
        format!("SERVER URL: {}", ui.server_url),
        "+ ADD IGNORE PATTERN...".to_string(),
    ];

    for (i, label) in rows.iter().enumerate() {
        let y = 100 + i * 32;
        if ui.config_cursor == i {
            fill_rect(buf, 16, y - 4, SCREEN_W - 32, 26, ROW_SELECTED);
        }
        let color = if i == 2 { TEXT_ACCENT } else { TEXT_WHITE };
        draw_text(buf, 24, y, label, color);
    }

    draw_text(buf, 20, 210, "IGNORED PATHS:", TEXT_MUTED);
    for (idx, pat) in ui.ignore_list.iter().take(9).enumerate() {
        let row_idx = 3 + idx;
        let y = 238 + idx * 28;
        if ui.config_cursor == row_idx {
            fill_rect(buf, 16, y - 4, SCREEN_W - 32, 24, ROW_SELECTED);
        }
        draw_text(buf, 36, y, &format!("- {}", pat), TEXT_WHITE);
    }
}
