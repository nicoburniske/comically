use comically_core::ComicConfig;
use std::fs;

pub fn load() -> Option<ComicConfig> {
    let path = std::env::home_dir()?.join(".config/comically/config.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
}

pub fn save(config: &ComicConfig) -> Option<()> {
    let directory = std::env::home_dir()?.join(".config/comically");
    fs::create_dir_all(&directory).ok()?;
    serde_json::to_string_pretty(config)
        .ok()
        .and_then(|contents| fs::write(directory.join("config.json"), contents).ok())
}
