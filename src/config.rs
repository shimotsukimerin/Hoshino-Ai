use anyhow::{Context, Result};
use poise::serenity_prelude::Colour;
use serde::Deserialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub discord: DiscordConfig,
    #[serde(default)]
    pub player: PlayerConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscordConfig {
    pub token: String,
    #[serde(default = "default_prefix")]
    pub prefix: String,
    #[serde(default = "default_main_color")]
    pub main_color: String,
    #[serde(default = "default_error_color")]
    pub error_color: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerConfig {
    #[serde(default = "default_volume")]
    pub default_volume: u8,
    #[serde(default = "default_true")]
    pub leave_on_empty: bool,
    #[serde(default = "default_empty_leave_seconds")]
    pub empty_leave_seconds: u64,
    #[serde(default = "default_true")]
    pub leave_on_stop: bool,
    #[serde(default)]
    pub leave_on_finish: bool,
    #[serde(default = "default_yt_dlp")]
    pub yt_dlp_path: String,
    #[serde(default = "default_ffmpeg")]
    pub ffmpeg_path: String,
    #[serde(default = "default_js_runtime")]
    pub yt_dlp_js_runtime: String,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            default_volume: default_volume(),
            leave_on_empty: true,
            empty_leave_seconds: default_empty_leave_seconds(),
            leave_on_stop: true,
            leave_on_finish: false,
            yt_dlp_path: default_yt_dlp(),
            ffmpeg_path: default_ffmpeg(),
            yt_dlp_js_runtime: default_js_runtime(),
        }
    }
}

impl AppConfig {
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        let raw = fs::read_to_string(path.as_ref())
            .with_context(|| format!("Failed to read config file: {}", path.as_ref().display()))?;
        let mut cfg: AppConfig = toml::from_str(&raw).context("Failed to parse config.toml")?;

        if let Ok(token) = std::env::var("DISCORD_TOKEN") {
            if !token.trim().is_empty() {
                cfg.discord.token = token;
            }
        }

        Ok(cfg)
    }

    pub fn main_colour(&self) -> Colour {
        parse_colour(&self.discord.main_color, Colour::BLURPLE)
    }

    pub fn error_colour(&self) -> Colour {
        parse_colour(&self.discord.error_color, Colour::RED)
    }
}

pub fn parse_colour(input: &str, fallback: Colour) -> Colour {
    let trimmed = input.trim().trim_start_matches('#');
    if let Ok(val) = u32::from_str_radix(trimmed, 16) {
        return Colour::new(val);
    }
    match input.trim().to_ascii_lowercase().as_str() {
        "red" => Colour::RED,
        "blue" => Colour::BLUE,
        "purple" => Colour::PURPLE,
        "green" => Colour::DARK_GREEN,
        "yellow" => Colour::GOLD,
        _ => fallback,
    }
}

fn default_prefix() -> String {
    "!".to_string()
}
fn default_main_color() -> String {
    "#5865F2".to_string()
}
fn default_error_color() -> String {
    "#ED4245".to_string()
}
fn default_volume() -> u8 {
    50
}
fn default_true() -> bool {
    true
}
fn default_empty_leave_seconds() -> u64 {
    60
}
fn default_yt_dlp() -> String {
    "yt-dlp".to_string()
}
fn default_ffmpeg() -> String {
    "ffmpeg".to_string()
}
fn default_js_runtime() -> String {
    "deno".to_string()
}
