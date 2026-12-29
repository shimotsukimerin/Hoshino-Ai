use anyhow::{anyhow, Context, Result};
use poise::serenity_prelude::UserId;
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct Track {
    pub title: String,
    pub webpage_url: String,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
    pub uploader: Option<String>,
    pub view_count: Option<u64>,
    pub requester_id: UserId,
    pub requester_name: String,
    pub requester_avatar: String,
}

impl Track {
    pub fn formatted_duration(&self) -> String {
        match self.duration {
            Some(d) => format_duration(d),
            None => "LIVE".to_string(),
        }
    }
}

pub fn format_duration(d: Duration) -> String {
    let total = d.as_secs();
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

pub enum ResolveResult {
    Single(Track),
    Playlist { title: String, tracks: Vec<Track> },
}

#[derive(Debug, Deserialize)]
struct YtDlpOutput {
    #[serde(rename = "_type")]
    kind: Option<String>,
    title: Option<String>,
    webpage_url: Option<String>,
    url: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    uploader: Option<String>,
    view_count: Option<u64>,
    entries: Option<Vec<YtDlpEntry>>,
}

#[derive(Debug, Deserialize)]
struct YtDlpEntry {
    id: Option<String>,
    title: Option<String>,
    webpage_url: Option<String>,
    url: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    thumbnails: Option<Vec<YtDlpThumb>>,
    uploader: Option<String>,
    view_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct YtDlpThumb {
    url: String,
}

#[derive(Debug, Deserialize)]
struct SpotifyOEmbed {
    title: Option<String>,
}

pub async fn resolve_query(
    http: &Client,
    yt_dlp_path: &str,
    js_runtime: &str,
    raw_query: &str,
    requester_id: UserId,
    requester_name: String,
    requester_avatar: String,
) -> Result<ResolveResult> {
    let query = raw_query.trim();
    let target = if query.contains("open.spotify.com/track/") {
        resolve_spotify_track_query(http, query).await?
    } else if query.starts_with("http://") || query.starts_with("https://") {
        query.to_string()
    } else {
        format!("ytsearch1:{query}")
    };

    let output = Command::new(yt_dlp_path)
        .args([
            "--js-runtimes",
            js_runtime,
            "--dump-single-json",
            "--flat-playlist",
            "--no-warnings",
            "--skip-download",
            &target,
        ])
        .output()
        .await
        .with_context(|| {
            format!("Failed to run `{yt_dlp_path}`. Make sure yt-dlp is installed and in PATH.")
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("yt-dlp error: {}", stderr.trim()));
    }

    let parsed: YtDlpOutput = serde_json::from_slice(&output.stdout)
        .context("Failed to parse JSON metadata from yt-dlp")?;

    let is_search = target.starts_with("ytsearch");
    if let Some(entries) = parsed.entries {
        let mut tracks = Vec::new();
        for entry in entries {
            if let Some(track) = entry_to_track(
                entry,
                requester_id,
                &requester_name,
                &requester_avatar,
            ) {
                tracks.push(track);
            }
        }
        if tracks.is_empty() {
            return Err(anyhow!("No playable tracks found for `{raw_query}`."));
        }
        if is_search || tracks.len() == 1 && parsed.kind.as_deref() != Some("playlist") {
            return Ok(ResolveResult::Single(tracks.remove(0)));
        }
        let title = parsed.title.unwrap_or_else(|| "Playlist".to_string());
        return Ok(ResolveResult::Playlist { title, tracks });
    }

    let webpage_url = parsed
        .webpage_url
        .or(parsed.url)
        .unwrap_or_else(|| target.clone());
    let track = Track {
        title: parsed.title.unwrap_or_else(|| "Unknown Title".to_string()),
        webpage_url,
        duration: parsed
            .duration
            .filter(|d| *d > 0.0)
            .map(|d| Duration::from_secs(d as u64)),
        thumbnail: parsed.thumbnail,
        uploader: parsed.uploader,
        view_count: parsed.view_count,
        requester_id,
        requester_name,
        requester_avatar,
    };

    Ok(ResolveResult::Single(track))
}

fn entry_to_track(
    entry: YtDlpEntry,
    requester_id: UserId,
    requester_name: &str,
    requester_avatar: &str,
) -> Option<Track> {
    let url = entry
        .webpage_url
        .or_else(|| {
            entry.url.map(|u| {
                if u.starts_with("http://") || u.starts_with("https://") {
                    u
                } else {
                    format!("https://www.youtube.com/watch?v={u}")
                }
            })
        })
        .or_else(|| {
            entry
                .id
                .map(|id| format!("https://www.youtube.com/watch?v={id}"))
        })?;

    let thumb = entry.thumbnail.or_else(|| {
        entry
            .thumbnails
            .and_then(|mut list| list.pop().map(|t| t.url))
    });

    Some(Track {
        title: entry.title.unwrap_or_else(|| "Unknown Title".to_string()),
        webpage_url: url,
        duration: entry
            .duration
            .filter(|d| *d > 0.0)
            .map(|d| Duration::from_secs(d as u64)),
        thumbnail: thumb,
        uploader: entry.uploader,
        view_count: entry.view_count,
        requester_id,
        requester_name: requester_name.to_string(),
        requester_avatar: requester_avatar.to_string(),
    })
}

async fn resolve_spotify_track_query(http: &Client, url: &str) -> Result<String> {
    let resp = http
        .get("https://open.spotify.com/oembed")
        .query(&[("url", url)])
        .send()
        .await
        .context("Failed to fetch Spotify metadata")?;

    if !resp.status().is_success() {
        return Err(anyhow!("Could not resolve Spotify URL ({})", resp.status()));
    }

    let data: SpotifyOEmbed = resp.json().await?;
    let title = data
        .title
        .ok_or_else(|| anyhow!("Spotify oEmbed returned no track title"))?;
    Ok(format!("ytsearch1:{title} audio"))
}

pub async fn find_related_track(
    http: &Client,
    yt_dlp_path: &str,
    js_runtime: &str,
    last_track: &Track,
    bot_id: UserId,
    bot_name: String,
    bot_avatar: String,
) -> Result<Track> {
    let search_term = match &last_track.uploader {
        Some(artist) if !artist.is_empty() => format!("ytsearch3:{} {} music", artist, last_track.title),
        _ => format!("ytsearch3:{} mix", last_track.title),
    };

    let output = Command::new(yt_dlp_path)
        .args([
            "--js-runtimes",
            js_runtime,
            "--dump-single-json",
            "--flat-playlist",
            "--no-warnings",
            "--skip-download",
            &search_term,
        ])
        .output()
        .await?;

    if !output.status.success() {
        return Err(anyhow!("Failed to find related track for autoplay"));
    }

    let parsed: YtDlpOutput = serde_json::from_slice(&output.stdout)?;
    let entries = parsed.entries.unwrap_or_default();
    for entry in entries {
        if let Some(track) = entry_to_track(entry, bot_id, &bot_name, &bot_avatar) {
            if track.webpage_url != last_track.webpage_url && track.title != last_track.title {
                return Ok(track);
            }
        }
    }

    let _ = http;
    Err(anyhow!("No related track found"))
}
