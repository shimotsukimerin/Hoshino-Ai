use crate::player::filters::is_valid_filter;
use crate::player::manager::get_member_voice_channel;
use crate::player::queue::RepeatMode;
use crate::state::{AppState, Error};
use poise::serenity_prelude::{
    self as serenity, ActivityData, ComponentInteraction, ComponentInteractionDataKind,
    CreateEmbed, CreateEmbedFooter, CreateInteractionResponse, CreateInteractionResponseMessage,
    CreateMessage, EditInteractionResponse, FullEvent, GuildId, Interaction, OnlineStatus,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info};

pub async fn handle_event(
    ctx: &serenity::Context,
    event: &FullEvent,
    _framework: poise::FrameworkContext<'_, AppState, Error>,
    state: &AppState,
) -> Result<(), Error> {
    match event {
        FullEvent::Ready { data_about_bot } => {
            ctx.set_presence(Some(ActivityData::listening("you.")), OnlineStatus::Online);
            info!("Logged in as {}", data_about_bot.user.name);
        }
        FullEvent::VoiceStateUpdate { new, .. } => {
            if state.config.player.leave_on_empty {
                if let Some(guild_id) = new.guild_id {
                    check_empty_voice(ctx.clone(), state.music.clone(), guild_id).await;
                }
            }
        }
        FullEvent::InteractionCreate {
            interaction: Interaction::Component(component),
        } => {
            if component.data.custom_id.starts_with("music:") {
                if let Err(err) = handle_player_component(ctx, component, state).await {
                    error!("Player component error: {err:#}");
                }
            }
        }
        _ => {}
    }

    Ok(())
}

async fn check_empty_voice(
    ctx: serenity::Context,
    music: Arc<crate::player::manager::MusicManager>,
    guild_id: GuildId,
) {
    let bot_id = ctx.cache.current_user().id;
    let Some(bot_vc) = get_member_voice_channel(&ctx, guild_id, bot_id) else {
        return;
    };

    if count_human_listeners(&ctx, guild_id, bot_vc) > 0 {
        return;
    }

    let delay = music.config.player.empty_leave_seconds;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay)).await;

        let Some(current_vc) = get_member_voice_channel(&ctx, guild_id, bot_id) else {
            return;
        };
        if count_human_listeners(&ctx, guild_id, current_vc) > 0 {
            return;
        }

        let text_channel = if let Some(q_arc) = music.get_queue(guild_id) {
            let mut q = q_arc.lock().await;
            let ch = q.text_channel;
            q.clear_all();
            ch
        } else {
            None
        };
        music.queues.remove(&guild_id);

        if let Some(songbird) = songbird::get(&ctx).await {
            let _ = songbird.remove(guild_id).await;
        }

        if let Some(ch) = text_channel {
            let embed = CreateEmbed::new()
                .colour(music.config.error_colour())
                .description("Voice channel is empty! Leaving the voice channel.");
            let _ = ch.send_message(&ctx.http, CreateMessage::new().embed(embed)).await;
        }
    });
}

fn count_human_listeners(
    ctx: &serenity::Context,
    guild_id: GuildId,
    channel_id: serenity::ChannelId,
) -> usize {
    let Some(guild) = ctx.cache.guild(guild_id) else {
        return 0;
    };
    guild
        .voice_states
        .values()
        .filter(|vs| vs.channel_id == Some(channel_id))
        .filter(|vs| {
            guild
                .members
                .get(&vs.user_id)
                .map(|m| !m.user.bot)
                .unwrap_or(vs.user_id != ctx.cache.current_user().id)
        })
        .count()
}

async fn handle_player_component(
    ctx: &serenity::Context,
    component: &ComponentInteraction,
    state: &AppState,
) -> Result<(), Error> {
    let Some(guild_id) = component.guild_id else {
        return Ok(());
    };

    let bot_id = ctx.cache.current_user().id;
    let user_vc = get_member_voice_channel(ctx, guild_id, component.user.id);
    let bot_vc = get_member_voice_channel(ctx, guild_id, bot_id);

    if user_vc.is_none() || user_vc != bot_vc {
        let embed = CreateEmbed::new()
            .colour(state.config.error_colour())
            .description("You must be connected to my Voice Channel to use player controls.");
        component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .ephemeral(true),
                ),
            )
            .await?;
        return Ok(());
    }

    component
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Defer(CreateInteractionResponseMessage::new()),
        )
        .await?;

    let Some(queue_arc) = state.music.get_queue(guild_id) else {
        return edit_component_error(ctx, component, state, "No active music queue.").await;
    };

    let songbird = songbird::get(ctx)
        .await
        .expect("Songbird must be registered");
    let bot_user = ctx.cache.current_user().clone();
    let bot_info = (bot_user.id, bot_user.name.clone(), bot_user.face());

    let reply_text: Result<String, Error> = match component.data.custom_id.as_str() {
        "music:filters" => {
            let selected = match &component.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.first().cloned().unwrap_or_default()
                }
                _ => String::new(),
            };
            let (pos, status, active) = {
                let mut q = queue_arc.lock().await;
                if is_valid_filter(&selected) {
                    if let Some(idx) = q.filters.iter().position(|f| f == &selected) {
                        q.filters.remove(idx);
                    } else {
                        q.filters.push(selected);
                    }
                }
                let active = if q.filters.is_empty() {
                    "OFF".to_string()
                } else {
                    q.filters.join(", ")
                };
                (q.current_position(), q.status_line(), active)
            };

            state
                .music
                .restart_current_at(
                    Arc::clone(&ctx.http),
                    songbird,
                    guild_id,
                    pos,
                    bot_info,
                )
                .await?;
            Ok(format!("**Current Queue Filters:** `{active}`\n\n{status}"))
        }
        "music:loop-song" => {
            let mut q = queue_arc.lock().await;
            q.repeat_mode = if q.repeat_mode == RepeatMode::Song {
                RepeatMode::Off
            } else {
                RepeatMode::Song
            };
            Ok(format!(
                "Loop mode changed to `{}`.\n\n{}",
                q.repeat_mode.label(),
                q.status_line()
            ))
        }
        "music:loop-queue" => {
            let mut q = queue_arc.lock().await;
            q.repeat_mode = if q.repeat_mode == RepeatMode::Queue {
                RepeatMode::Off
            } else {
                RepeatMode::Queue
            };
            Ok(format!(
                "Loop mode changed to `{}`.\n\n{}",
                q.repeat_mode.label(),
                q.status_line()
            ))
        }
        "music:previous" => {
            let track = state
                .music
                .play_previous(Arc::clone(&ctx.http), songbird, guild_id, bot_info)
                .await?;
            Ok(format!("Playing previous song: **{}**.", track.title))
        }
        "music:pause" => {
            let mut q = queue_arc.lock().await;
            if q.paused {
                if let Some(paused_at) = q.paused_elapsed.take() {
                    q.seek_offset = paused_at;
                    q.started_at = Some(Instant::now());
                }
                if let Some(handle) = &q.track_handle {
                    let _ = handle.play();
                }
                q.paused = false;
                Ok("Resumed the song.".to_string())
            } else {
                let elapsed = q.current_position();
                if let Some(handle) = &q.track_handle {
                    let _ = handle.pause();
                }
                q.paused = true;
                q.paused_elapsed = Some(elapsed);
                Ok("Paused the song.".to_string())
            }
        }
        "music:next" => {
            let next = state
                .music
                .advance_queue(Arc::clone(&ctx.http), songbird, guild_id, true, bot_info)
                .await?;
            Ok(match next {
                Some(t) => format!("Skipped to **{}**.", t.title),
                None => "Skipped. No more songs in the queue.".to_string(),
            })
        }
        "music:vol-up" => {
            let mut q = queue_arc.lock().await;
            q.volume = (q.volume.saturating_add(10)).min(150);
            if let Some(handle) = &q.track_handle {
                let _ = handle.set_volume(q.volume as f32 / 100.0);
            }
            Ok(format!(
                "Volume changed to `{}%`.\n\n{}",
                q.volume,
                q.status_line()
            ))
        }
        "music:vol-down" => {
            let mut q = queue_arc.lock().await;
            q.volume = q.volume.saturating_sub(10);
            if let Some(handle) = &q.track_handle {
                let _ = handle.set_volume(q.volume as f32 / 100.0);
            }
            Ok(format!(
                "Volume changed to `{}%`.\n\n{}",
                q.volume,
                q.status_line()
            ))
        }
        "music:backward" => {
            let new_pos = {
                let q = queue_arc.lock().await;
                q.current_position().saturating_sub(Duration::from_secs(10))
            };
            state
                .music
                .restart_current_at(Arc::clone(&ctx.http), songbird, guild_id, new_pos, bot_info)
                .await?;
            Ok("Rewound 10 seconds.".to_string())
        }
        "music:forward" => {
            let new_pos = {
                let q = queue_arc.lock().await;
                q.current_position() + Duration::from_secs(10)
            };
            state
                .music
                .restart_current_at(Arc::clone(&ctx.http), songbird, guild_id, new_pos, bot_info)
                .await?;
            Ok("Forwarded 10 seconds.".to_string())
        }
        "music:stop" => {
            {
                let mut q = queue_arc.lock().await;
                q.clear_all();
            }
            if state.config.player.leave_on_stop {
                let _ = songbird.remove(guild_id).await;
                state.music.queues.remove(&guild_id);
            }
            Ok("Stopped playing.".to_string())
        }
        _ => return Ok(()),
    };

    match reply_text {
        Ok(desc) => {
            let embed = CreateEmbed::new()
                .colour(state.config.main_colour())
                .description(desc)
                .footer(
                    CreateEmbedFooter::new(format!("Commanded by {}", component.user.name))
                        .icon_url(component.user.face()),
                );
            component
                .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
                .await?;
        }
        Err(err) => {
            edit_component_error(ctx, component, state, &err.to_string()).await?;
        }
    }

    Ok(())
}

async fn edit_component_error(
    ctx: &serenity::Context,
    component: &ComponentInteraction,
    state: &AppState,
    msg: &str,
) -> Result<(), Error> {
    let embed = CreateEmbed::new()
        .colour(state.config.error_colour())
        .description(msg)
        .footer(
            CreateEmbedFooter::new(format!("Commanded by {}", component.user.name))
                .icon_url(component.user.face()),
        );
    component
        .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}
