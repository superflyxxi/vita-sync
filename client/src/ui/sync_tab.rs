use super::draw::{
    draw_text, fill_rect, HEADER_BG, KEY_BG, SCREEN_W, TAB_ACTIVE, TEXT_ACCENT, TEXT_ERROR,
    TEXT_MUTED, TEXT_WHITE,
};
use super::{Action, AppStatus, UiState};
use vitasdk_sys::{SCE_CTRL_CROSS, SCE_CTRL_TRIANGLE};

pub fn handle_input(pressed: u32) -> Action {
    if (pressed & SCE_CTRL_CROSS) != 0 {
        Action::TriggerSync
    } else if (pressed & SCE_CTRL_TRIANGLE) != 0 {
        Action::TriggerFullSync
    } else {
        Action::None
    }
}

pub unsafe fn draw(ui: &UiState, buf: *mut u32) {
    let is_busy = ui.status == AppStatus::Syncing;
    let btn_color = if is_busy { KEY_BG } else { TAB_ACTIVE };
    fill_rect(buf, 20, 68, 280, 42, btn_color);
    draw_text(
        buf,
        32,
        81,
        if is_busy { "  SYNCING..." } else { "[X] SYNC NOW" },
        TEXT_WHITE,
    );

    draw_text(buf, 320, 72, "[TRIANGLE] FULL RESCAN", TEXT_MUTED);
    draw_text(buf, 320, 94, "[CIRCLE] EXIT", TEXT_MUTED);

    let (status_text, status_color) = match &ui.status {
        AppStatus::Idle => (format!("READY (LAST: {})", ui.last_sync_str), TEXT_MUTED),
        AppStatus::Syncing => ("SYNCING IN PROGRESS...".into(), TEXT_ACCENT),
        AppStatus::Success(msg) => (msg.clone(), TEXT_ACCENT),
        AppStatus::Error(err) => (format!("ERROR: {}", err), TEXT_ERROR),
    };
    draw_text(buf, 20, 124, &status_text, status_color);
    fill_rect(buf, 20, 150, SCREEN_W - 40, 2, HEADER_BG);

    for (i, line) in ui.logs.iter().enumerate() {
        draw_text(buf, 20, 164 + i * 18, line, TEXT_WHITE);
    }
}
