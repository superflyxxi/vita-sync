mod scan;
mod transfer;

pub use scan::discover_merged_games;
pub use transfer::{backup_single_game, restore_single_game};

#[derive(Clone)]
pub struct GameEntry {
    pub prefix: String,
    pub name: String,
    pub locations: Vec<(String, String)>, // (sub_key, full_local_path)
    pub is_dir: bool,
    pub is_local: bool,
    pub is_remote: bool,
}

impl GameEntry {
    pub fn display_label(&self) -> String {
        let loc = match (self.is_local, self.is_remote) {
            (true, true) => "LR",
            (true, false) => "L ",
            (false, true) => "R ",
            (false, false) => "  ",
        };
        let display_name = if self.is_dir {
            self.name.as_str()
        } else {
            self.name.rsplit('/').next().unwrap_or(&self.name)
        };
        format!("[{}] [{}] {}", loc, self.prefix, display_name)
    }
}
