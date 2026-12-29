use crate::config::AppConfig;
use crate::player::filters::{build_ffmpeg_filter_chain, ALL_FILTERS};
use crate::player::queue::{GuildQueue, RepeatMode};
use crate::player::ytdlp::{find_related_track, Track};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use dashmap::DashMap;
use poise::serenity_prelude::{
    self as serenity, ButtonStyle, ChannelId, CreateActionRow, CreateButton, CreateEmbed,
    CreateEmbedFooter, CreateMessage, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption, GuildId, Http, ReactionType, UserId,
};
use reqwest::Client;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::core::io::ReadOnlySource;
use songbird::input::{AudioStream, ChildContainer, Input, LiveInput, RawAdapter};
use songbird::Songbird;
use std::process::{Command as StdCommand, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tracing::{error, info, warn};

pub struct MusicManager {
    pub queues: DashMap<GuildId, Arc<Mutex<GuildQueue>>>,
    pub config: AppConfig,
    pub http: Client,
}

impl std::fmt::Debug for MusicManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicManager")
            .field("active_queues", &self.queues.len())
            .finish()
    }
}

impl MusicManager {
    pub fn new(config: AppConfig, http: Client) -> Self {
        Self {
            queues: DashMap::new(),
            config,
            http,
        }
    }

    pub fn get_or_create_queue(&self, guild_id: GuildId) -> Arc<Mutex<GuildQueue>> {
        self.queues
            .entry(guild_id)
            .or_insert_with(|| Arc::new(Mutex::new(GuildQueue::new(self.config.player.default_volume))))
            .value()
            .clone()
    }

    pub fn get_queue(&self, guild_id: GuildId) -> Option<Arc<Mutex<GuildQueue>>> {
        self.queues.get(&guild_id).map(|q| q.value().clone())
    }

    pub async fn start_track(
        self: &Arc<Self>,
        discord_http: Arc<Http>,
        songbird: Arc<Songbird>,
        guild_id: GuildId,
        track: Track,
        seek: Duration,
        announce: bool,
        bot_info: (UserId, String, String),
    ) -> Result<()> {
        let queue_arc = self.get_or_create_queue(guild_id);

        let (filters, volume, text_channel, generation) = {
            let mut q = queue_arc.lock().await;
            q.stop_handle();
            q.current = Some(track.clone());
            q.seek_offset = seek;
            q.started_at = Some(Instant::now());
            q.paused_elapsed = None;
            q.paused = false;
            (q.filters.clone(), q.volume, q.text_channel, q.generation)
        };

        let input = spawn_ytdlp_ffmpeg_input(
            &self.config.player.yt_dlp_path,
            &self.config.player.ffmpeg_path,
            &self.config.player.yt_dlp_js_runtime,
            &track.webpage_url,
            seek,
            &filters,
        )?;

        let call_arc = songbird
            .get(guild_id)
            .ok_or_else(|| anyhow!("Bot is not connected to a voice channel."))?;

        let handle = {
            let mut call = call_arc.lock().await;
            call.play_only_input(input)
        };

        let _ = handle.set_volume(volume as f32 / 100.0);

        let end_handler = TrackEndHandler {
            manager: Arc::clone(self),
            discord_http: Arc::clone(&discord_http),
            songbird: Arc::clone(&songbird),
            guild_id,
            expected_generation: generation,
            bot_info,
        };
        let _ = handle.add_event(Event::Track(TrackEvent::End), end_handler);
        let _ = handle.add_event(
            Event::Track(TrackEvent::Error),
            TrackLogHandler {
                label: format!("ERROR ({})", track.title),
            },
        );
        let _ = handle.add_event(
            Event::Track(TrackEvent::Playable),
            TrackLogHandler {
                label: format!("PLAYABLE ({})", track.title),
            },
        );

        {
            let mut q = queue_arc.lock().await;
            if q.generation == generation {
                q.track_handle = Some(handle);
            } else {
                let _ = handle.stop();
                return Ok(());
            }
        }

        if announce {
            if let Some(channel_id) = text_channel {
                let embed = build_now_playing_embed(&self.config, &track);
                let components = build_player_components();
                let msg = CreateMessage::new().embed(embed).components(components);
                if let Err(err) = channel_id.send_message(&discord_http, msg).await {
                    warn!("Failed to send Now Playing message: {err}");
                }
            }
        }

        Ok(())
    }

    pub async fn advance_queue(
        self: &Arc<Self>,
        discord_http: Arc<Http>,
        songbird: Arc<Songbird>,
        guild_id: GuildId,
        manual_skip: bool,
        bot_info: (UserId, String, String),
    ) -> Result<Option<Track>> {
        let queue_arc = self.get_or_create_queue(guild_id);

        let (next_track, last_track, autoplay_enabled, text_channel) = {
            let mut q = queue_arc.lock().await;
            let finished = q.current.take();

            let next = if !manual_skip && q.repeat_mode == RepeatMode::Song {
                finished.clone()
            } else {
                if let Some(prev) = finished.clone() {
                    if q.repeat_mode == RepeatMode::Queue {
                        q.upcoming.push_back(prev.clone());
                    }
                    q.previous.push(prev);
                    if q.previous.len() > 50 {
                        q.previous.remove(0);
                    }
                }
                q.upcoming.pop_front()
            };

            if next.is_none() {
                q.stop_handle();
            }

            (next, finished, q.autoplay, q.text_channel)
        };

        if let Some(track) = next_track {
            self.start_track(
                discord_http,
                songbird,
                guild_id,
                track.clone(),
                Duration::ZERO,
                true,
                bot_info,
            )
            .await?;
            return Ok(Some(track));
        }

        // Autoplay fallback
        if autoplay_enabled {
            if let Some(last) = last_track {
                let (bot_id, bot_name, bot_avatar) = bot_info.clone();
                match find_related_track(
                    &self.http,
                    &self.config.player.yt_dlp_path,
                    &self.config.player.yt_dlp_js_runtime,
                    &last,
                    bot_id,
                    bot_name,
                    bot_avatar,
                )
                .await
                {
                    Ok(related) => {
                        self.start_track(
                            discord_http,
                            songbird,
                            guild_id,
                            related.clone(),
                            Duration::ZERO,
                            true,
                            bot_info,
                        )
                        .await?;
                        return Ok(Some(related));
                    }
                    Err(err) => {
                        warn!("Autoplay failed: {err}");
                        if let Some(ch) = text_channel {
                            let embed = CreateEmbed::new()
                                .colour(self.config.error_colour())
                                .description("Autoplay couldn't find a related track to play.");
                            let _ = ch.send_message(&discord_http, CreateMessage::new().embed(embed)).await;
                        }
                    }
                }
            }
        }

        if self.config.player.leave_on_finish {
            let _ = songbird.remove(guild_id).await;
            self.queues.remove(&guild_id);
        }

        Ok(None)
    }

    pub async fn play_previous(
        self: &Arc<Self>,
        discord_http: Arc<Http>,
        songbird: Arc<Songbird>,
        guild_id: GuildId,
        bot_info: (UserId, String, String),
    ) -> Result<Track> {
        let queue_arc = self.get_or_create_queue(guild_id);
        let prev_track = {
            let mut q = queue_arc.lock().await;
            let Some(prev) = q.previous.pop() else {
                return Err(anyhow!("There is no previous song in history."));
            };
            if let Some(curr) = q.current.take() {
                q.upcoming.push_front(curr);
            }
            prev
        };

        self.start_track(
            discord_http,
            songbird,
            guild_id,
            prev_track.clone(),
            Duration::ZERO,
            true,
            bot_info,
        )
        .await?;

        Ok(prev_track)
    }

    pub async fn restart_current_at(
        self: &Arc<Self>,
        discord_http: Arc<Http>,
        songbird: Arc<Songbird>,
        guild_id: GuildId,
        seek: Duration,
        bot_info: (UserId, String, String),
    ) -> Result<()> {
        let queue_arc = self.get_or_create_queue(guild_id);
        let track = {
            let q = queue_arc.lock().await;
            q.current
                .clone()
                .ok_or_else(|| anyhow!("Nothing is currently playing."))?
        };

        self.start_track(
            discord_http,
            songbird,
            guild_id,
            track,
            seek,
            false,
            bot_info,
        )
        .await
    }
}

struct TrackLogHandler {
    label: String,
}

#[async_trait]
impl VoiceEventHandler for TrackLogHandler {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        match ctx {
            EventContext::Track(states) => {
                for (state, _handle) in *states {
                    info!(
                        "[Track {}] playing={:?} ready={:?} pos={:?} vol={}",
                        self.label, state.playing, state.ready, state.position, state.volume
                    );
                }
            }
            _ => info!("[Track {}] event fired", self.label),
        }
        None
    }
}

struct TrackEndHandler {
    manager: Arc<MusicManager>,
    discord_http: Arc<Http>,
    songbird: Arc<Songbird>,
    guild_id: GuildId,
    expected_generation: u64,
    bot_info: (UserId, String, String),
}

#[async_trait]
impl VoiceEventHandler for TrackEndHandler {
    async fn act(&self, _ctx: &EventContext<'_>) -> Option<Event> {
        let Some(queue_arc) = self.manager.get_queue(self.guild_id) else {
            return None;
        };

        {
            let q = queue_arc.lock().await;
            if q.generation != self.expected_generation {
                // Stopped/skipped/seeked manually — ignore stale End event
                return None;
            }
        }

        if let Err(err) = self
            .manager
            .advance_queue(
                Arc::clone(&self.discord_http),
                Arc::clone(&self.songbird),
                self.guild_id,
                false,
                self.bot_info.clone(),
            )
            .await
        {
            error!("Error advancing queue in guild {}: {err:#}", self.guild_id);
        }

        None
    }
}

fn spawn_ytdlp_ffmpeg_input(
    yt_dlp_path: &str,
    ffmpeg_path: &str,
    js_runtime: &str,
    webpage_url: &str,
    seek: Duration,
    filters: &[String],
) -> Result<Input> {
    let mut yt_child = StdCommand::new(yt_dlp_path)
        .args([
            "--js-runtimes",
            js_runtime,
            "-f",
            "bestaudio[ext=webm]/bestaudio/best",
            "--no-playlist",
            "--no-warnings",
            "-q",
            "--buffer-size",
            "16K",
            "-o",
            "-",
            webpage_url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| {
            format!("Failed to start `{yt_dlp_path}`. Make sure yt-dlp is installed and in PATH.")
        })?;

    let yt_stdout = yt_child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Failed to capture yt-dlp stdout pipe"))?;

    let mut ff_cmd = StdCommand::new(ffmpeg_path);
    ff_cmd.args([
        "-fflags",
        "+nobuffer",
        "-probesize",
        "32768",
        "-analyzeduration",
        "0",
        "-i",
        "pipe:0",
    ]);

    if seek > Duration::ZERO {
        ff_cmd.args(["-ss", &seek.as_secs().to_string()]);
    }

    if let Some(chain) = build_ffmpeg_filter_chain(filters) {
        ff_cmd.args(["-af", &chain]);
    }

    ff_cmd
        .args([
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-flush_packets",
            "1",
            "-loglevel",
            "error",
            "pipe:1",
        ])
        .stdin(Stdio::from(yt_stdout))
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let ff_child = ff_cmd.spawn().with_context(|| {
        format!("Failed to start `{ffmpeg_path}`. Make sure ffmpeg is installed and in PATH.")
    })?;

    let container = ChildContainer::from(vec![yt_child, ff_child]);
    let raw = RawAdapter::new(ReadOnlySource::new(container), 48_000, 2);
    Ok(Input::Live(
        LiveInput::Raw(AudioStream {
            input: Box::new(raw),
        }),
        None,
    ))
}

pub fn build_now_playing_embed(config: &AppConfig, track: &Track) -> CreateEmbed {
    let mut embed = CreateEmbed::new()
        .colour(config.main_colour())
        .description(format!(
            "Now Playing **[{} ({})]({})**",
            track.title,
            track.formatted_duration(),
            track.webpage_url
        ))
        .footer(
            CreateEmbedFooter::new(format!("Requested by {}", track.requester_name))
                .icon_url(&track.requester_avatar),
        );

    if let Some(thumb) = &track.thumbnail {
        embed = embed.thumbnail(thumb);
    }
    if let Some(uploader) = &track.uploader {
        embed = embed.field("👤 Channel", uploader, true);
    }
    if let Some(views) = track.view_count {
        embed = embed.field("👀 Views", format_with_commas(views), true);
    }

    embed
}

pub fn build_player_components() -> Vec<CreateActionRow> {
    let filter_options: Vec<CreateSelectMenuOption> = ALL_FILTERS
        .iter()
        .map(|(id, label, _)| CreateSelectMenuOption::new(*label, *id))
        .collect();

    let row1 = CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            "music:filters",
            CreateSelectMenuKind::String {
                options: filter_options,
            },
        )
        .placeholder("Select Audio Filter (Toggle ON/OFF)"),
    );

    let row2 = CreateActionRow::Buttons(vec![
        CreateButton::new("music:loop-song")
            .emoji(ReactionType::Unicode("🔂".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:previous")
            .emoji(ReactionType::Unicode("⏮️".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:pause")
            .emoji(ReactionType::Unicode("⏯️".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:next")
            .emoji(ReactionType::Unicode("⏭️".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:loop-queue")
            .emoji(ReactionType::Unicode("🔁".into()))
            .style(ButtonStyle::Secondary),
    ]);

    let row3 = CreateActionRow::Buttons(vec![
        CreateButton::new("music:vol-down")
            .emoji(ReactionType::Unicode("🔉".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:backward")
            .emoji(ReactionType::Unicode("⏪".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:stop")
            .emoji(ReactionType::Unicode("⏹️".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:forward")
            .emoji(ReactionType::Unicode("⏩".into()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("music:vol-up")
            .emoji(ReactionType::Unicode("🔊".into()))
            .style(ButtonStyle::Secondary),
    ]);

    vec![row1, row2, row3]
}

pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn get_member_voice_channel(
    ctx: &serenity::Context,
    guild_id: GuildId,
    user_id: UserId,
) -> Option<ChannelId> {
    let guild = ctx.cache.guild(guild_id)?;
    guild
        .voice_states
        .get(&user_id)
        .and_then(|vs| vs.channel_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use songbird::input::codecs::{get_codec_registry, get_probe};

    #[test]
    fn test_ytdlp_ffmpeg_songbird_decode() {
        let cfg = AppConfig::load("config.toml").expect("config.toml");
        let input = spawn_ytdlp_ffmpeg_input(
            &cfg.player.yt_dlp_path,
            &cfg.player.ffmpeg_path,
            &cfg.player.yt_dlp_js_runtime,
            "https://www.youtube.com/watch?v=CD-E-LDc384",
            Duration::ZERO,
            &[],
        )
        .expect("spawn failed");

        let Input::Live(live, _) = input else {
            panic!("expected Live input");
        };

        let promoted = live
            .promote(get_codec_registry(), get_probe())
            .expect("LiveInput::promote failed!");

        let LiveInput::Parsed(mut parsed) = promoted else {
            panic!("expected Parsed");
        };

        let packet = parsed.format.next_packet().expect("next_packet failed");
        let decoded = parsed.decoder.decode(&packet).expect("decode failed");
        println!(
            "DECODED OK! frames={} rate={} channels={}",
            decoded.frames(),
            decoded.spec().rate,
            decoded.spec().channels.count()
        );
        assert!(decoded.frames() > 0);
    }
}
