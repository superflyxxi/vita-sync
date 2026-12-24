use crate::config::LOG_FILE;
use std::fs::OpenOptions;
use std::io::Write;

pub fn log_msg(msg: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(LOG_FILE) {
        let _ = f.write_all(msg.as_bytes());
    }
}
