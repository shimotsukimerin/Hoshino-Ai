use crate::config::AppConfig;
use crate::player::manager::MusicManager;
use chrono::{DateTime, Utc};
use reqwest::Client;
use std::sync::Arc;

pub type Error = anyhow::Error;
pub type Context<'a> = poise::Context<'a, AppState, Error>;

#[derive(Debug)]
pub struct AppState {
    pub config: AppConfig,
    pub http: Client,
    pub music: Arc<MusicManager>,
    pub started_at: DateTime<Utc>,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        let http = Client::new();
        let music = Arc::new(MusicManager::new(config.clone(), http.clone()));
        Self {
            config,
            http,
            music,
            started_at: Utc::now(),
        }
    }
}
