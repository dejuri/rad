use serde::Deserialize;
use std::collections::HashMap;
use std::fs;

#[derive(Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub arch: ArchConfig,
    #[serde(default)]
    pub build: BuildConfig,
    #[serde(default)]
    pub repo: RepoConfig,
    #[serde(default, rename = "use")]
    pub use_cfg: UseConfig,
}

#[derive(Deserialize, Default)]
pub struct UseConfig {
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub package: HashMap<String, Vec<String>>,
}

impl UseConfig {

    pub fn effective(&self, atom: &str) -> Vec<String> {
        let mut set = Vec::new();
        apply_flags(&mut set, &self.flags);
        if let Some(over) = self.package.get(atom) {
            apply_flags(&mut set, over);
        }
        set
    }
}

fn apply_flags(set: &mut Vec<String>, items: &[String]) {
    for item in items {
        let item = item.trim();
        if let Some(name) = item.strip_prefix('-') {
            set.retain(|f| f != name);
        } else {
            let name = item.strip_prefix('+').unwrap_or(item);
            if !name.is_empty() && !set.iter().any(|f| f == name) {
                set.push(name.to_string());
            }
        }
    }
}

#[derive(Deserialize, Default)]
pub struct ArchConfig {
    #[serde(default)]
    pub multilib: bool,
}

#[derive(Deserialize, Default)]
pub struct BuildConfig {
    #[serde(default)]
    pub cores: u8,
    pub ask: bool,
    pub bin_cache_dir: String,
    #[serde(default)]
    pub allow_unfree: bool,
    #[serde(default)]
    pub spill_dir: String,
}

#[derive(Deserialize, Default)]
pub struct RepoConfig {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub overlays: Vec<String>,
}

fn expand_home(path: &str) -> String {
    if path.starts_with("~/") || path == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            let home_str = home.to_string_lossy();
            return path.replacen('~', &home_str, 1);
        }
    }
    path.to_string()
}

pub fn load_config() -> Config {
    let path = "/etc/rad/config.toml";
    match fs::read_to_string(path) {
        Ok(content) => {
            match toml::from_str::<Config>(&content) {
                Ok(mut config) => {
                    config.build.bin_cache_dir = expand_home(&config.build.bin_cache_dir);
                    config.build.spill_dir = expand_home(&config.build.spill_dir);
                    config.repo.overlays = config.repo.overlays
                        .into_iter()
                        .map(|p| expand_home(&p))
                        .collect();
                    config
                }
                Err(e) => {
                    eprintln!("Config error! Check your config, parser can't read it: {}", e);
                    Config::default()
                }
            }
        }
        Err(_) => {
            Config::default()
        }
    }
}