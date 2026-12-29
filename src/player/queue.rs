use crate::player::ytdlp::{format_duration, Track};
use poise::serenity_prelude::ChannelId;
use songbird::tracks::TrackHandle;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    Song,
    Queue,
}

impl RepeatMode {
    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "OFF",
            RepeatMode::Song => "This Song",
            RepeatMode::Queue => "All Queue",
        }
    }
}

pub struct GuildQueue {
    pub current: Option<Track>,
    pub upcoming: VecDeque<Track>,
    pub previous: Vec<Track>,
    pub volume: u8,
    pub repeat_mode: RepeatMode,
    pub autoplay: bool,
    pub filters: Vec<String>,
    pub paused: bool,
    pub text_channel: Option<ChannelId>,
    pub track_handle: Option<TrackHandle>,
    pub started_at: Option<Instant>,
    pub seek_offset: Duration,
    pub paused_elapsed: Option<Duration>,
    pub generation: u64,
}

impl GuildQueue {
    pub fn new(default_volume: u8) -> Self {
        Self {
            current: None,
            upcoming: VecDeque::new(),
            previous: Vec::new(),
            volume: default_volume.clamp(0, 150),
            repeat_mode: RepeatMode::Off,
            autoplay: false,
            filters: Vec::new(),
            paused: false,
            text_channel: None,
            track_handle: None,
            started_at: None,
            seek_offset: Duration::ZERO,
            paused_elapsed: None,
            generation: 0,
        }
    }

    pub fn current_position(&self) -> Duration {
        if let Some(paused_at) = self.paused_elapsed {
            return paused_at;
        }
        match self.started_at {
            Some(start) => self.seek_offset + start.elapsed(),
            None => self.seek_offset,
        }
    }

    pub fn status_line(&self) -> String {
        let filters = if self.filters.is_empty() {
            "OFF".to_string()
        } else {
            self.filters.join(", ")
        };
        format!(
            "**Volume:** `{}%` | **Filters:** `{}` | **Loop:** `{}` | **Autoplay:** `{}`",
            self.volume,
            filters,
            self.repeat_mode.label(),
            if self.autoplay { "ON" } else { "OFF" }
        )
    }

    pub fn progress_bar(&self, width: usize) -> String {
        let pos = self.current_position();
        let Some(total) = self.current.as_ref().and_then(|t| t.duration) else {
            return format!("`{}` ▬▬▬▬▬▬▬▬▬▬ `LIVE`", format_duration(pos));
        };
        let total_secs = total.as_secs().max(1);
        let pos_secs = pos.as_secs().min(total_secs);
        let filled = ((pos_secs as f64 / total_secs as f64) * width as f64).round() as usize;
        let filled = filled.min(width);
        let mut bar = String::new();
        for i in 0..width {
            if i == filled {
                bar.push('🔘');
            } else {
                bar.push('▬');
            }
        }
        format!(
            "`{}` {} `{}`",
            format_duration(Duration::from_secs(pos_secs)),
            bar,
            format_duration(total)
        )
    }

    pub fn stop_handle(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(handle) = self.track_handle.take() {
            let _ = handle.stop();
        }
        self.started_at = None;
        self.paused_elapsed = None;
        self.paused = false;
    }

    pub fn clear_all(&mut self) {
        self.stop_handle();
        self.current = None;
        self.upcoming.clear();
        self.previous.clear();
        self.seek_offset = Duration::ZERO;
    }
}
