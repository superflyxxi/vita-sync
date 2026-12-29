use super::draw::{
    draw_text, fill_rect, GAMES_VISIBLE_ROWS, HEADER_BG, MAX_COLS, ROW_SELECTED, SCREEN_W,
    TEXT_ACCENT, TEXT_ERROR, TEXT_MUTED, TEXT_WHITE,
};
use super::{Action, AppStatus, UiState};
use vitasdk_sys::{
    SCE_CTRL_CROSS, SCE_CTRL_DOWN, SCE_CTRL_SQUARE, SCE_CTRL_TRIANGLE, SCE_CTRL_UP,
};

pub fn handle_input(ui: &mut UiState, pressed: u32) -> Action {
    let is_btn = |b: u32| (pressed & b) != 0;

    if is_btn(SCE_CTRL_UP) && ui.games_cursor > 0 {
        ui.games_cursor -= 1;
    } else if is_btn(SCE_CTRL_DOWN) && ui.games_cursor + 1 < ui.games.len() {
        ui.games_cursor += 1;
    } else if is_btn(SCE_CTRL_CROSS) {
        if let Some(g) = ui.games.get(ui.games_cursor).cloned() {
            return Action::BackupGame(g);
        }
    } else if is_btn(SCE_CTRL_SQUARE) {
        if let Some(g) = ui.games.get(ui.games_cursor).cloned() {
            return Action::RestoreGame(g);
        }
    } else if is_btn(SCE_CTRL_TRIANGLE) && !ui.games.is_empty() {
        return Action::BackupAllGames(ui.games.clone());
    }
    Action::None
}

pub unsafe fn draw(ui: &UiState, buf: *mut u32) {
    draw_text(
        buf,
        20,
        64,
        "[X] BACKUP  [SQ] RESTORE  [TRI] BACKUP ALL  [O] EXIT",
        TEXT_MUTED,
    );

    let (status_text, status_color) = match &ui.status {
        AppStatus::Idle => (
            format!("GAMES FOUND: {} (L=LOCAL, R=REMOTE)", ui.games.len()),
            TEXT_ACCENT,
        ),
        AppStatus::Syncing => ("TRANSFER IN PROGRESS...".into(), TEXT_ACCENT),
        AppStatus::Success(msg) => (msg.clone(), TEXT_ACCENT),
        AppStatus::Error(err) => (format!("ERROR: {}", err), TEXT_ERROR),
    };
    draw_text(buf, 20, 88, &status_text, status_color);
    fill_rect(buf, 20, 112, SCREEN_W - 40, 2, HEADER_BG);

    if ui.games.is_empty() {
        draw_text(buf, 20, 130, "NO GAMES FOUND IN CONFIGURED GAME_DIRS.", TEXT_MUTED);
        return;
    }

    let start = if ui.games_cursor >= GAMES_VISIBLE_ROWS {
        ui.games_cursor + 1 - GAMES_VISIBLE_ROWS
    } else {
        0
    };

    for (row_offset, idx) in (start..ui.games.len()).take(GAMES_VISIBLE_ROWS).enumerate() {
        let y = 124 + row_offset * 30;
        if idx == ui.games_cursor {
            fill_rect(buf, 16, y - 4, SCREEN_W - 32, 26, ROW_SELECTED);
        }
        let game = &ui.games[idx];
        let label = game.display_label();
        let clipped = if label.len() > MAX_COLS {
            format!("{}...", &label[..MAX_COLS - 3])
        } else {
            label
        };
        let color = if game.is_local && game.is_remote {
            TEXT_ACCENT
        } else if game.is_local {
            TEXT_WHITE
        } else {
            TEXT_MUTED
        };
        draw_text(buf, 24, y, &clipped, color);
    }
}
