use crate::config::LOG_FILE;
use crate::ui::ui_log;
use std::fs::OpenOptions;
use std::io::Write;

pub fn log_msg(msg: &str) {
    ui_log(msg);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(LOG_FILE) {
        let _ = f.write_all(msg.as_bytes());
    }
}
