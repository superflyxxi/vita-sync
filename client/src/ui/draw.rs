use crate::font::glyph_8x8;

pub const SCREEN_W: usize = 960;
pub const SCREEN_H: usize = 544;
pub const SCREEN_STRIDE: usize = 960;
pub const MAX_LOGS: usize = 20;
pub const MAX_COLS: usize = 56;
pub const GAMES_VISIBLE_ROWS: usize = 13;

pub const BG_COLOR: u32 = 0xFF1E1A16;
pub const HEADER_BG: u32 = 0xFF332922;
pub const TAB_ACTIVE: u32 = 0xFF8C5A2B;
pub const ROW_SELECTED: u32 = 0xFF4A3B30;
pub const KEY_BG: u32 = 0xFF2D2723;
pub const TEXT_WHITE: u32 = 0xFFF2F2F2;
pub const TEXT_MUTED: u32 = 0xFFA09890;
pub const TEXT_ACCENT: u32 = 0xFF5CE68A;
pub const TEXT_ERROR: u32 = 0xFF5555FF;

pub unsafe fn fill_rect(ptr: *mut u32, x: usize, y: usize, w: usize, h: usize, color: u32) {
    for py in y..(y + h).min(SCREEN_H) {
        let row_start = py * SCREEN_STRIDE + x;
        let row_end = (py * SCREEN_STRIDE + x + w).min(SCREEN_STRIDE * SCREEN_H);
        if row_start < row_end {
            std::slice::from_raw_parts_mut(ptr.add(row_start), row_end - row_start).fill(color);
        }
    }
}

pub unsafe fn draw_text(ptr: *mut u32, x0: usize, y0: usize, text: &str, color: u32) {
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
