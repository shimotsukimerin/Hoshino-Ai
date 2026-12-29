#![allow(unreachable_code)] // poise::command macro emits unreachable_code with #[rest]

use crate::commands::{bot_info, reply_embed, reply_error, require_guild_and_voice};
use crate::player::ytdlp::{resolve_query, ResolveResult};
use crate::state::{Context, Error};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy)]
enum EnqueueMode {
    Back,
    Top,
    SkipNow,
}

/// Play a song or playlist from YouTube, SoundCloud, Spotify, or direct URL
#[poise::command(slash_command, prefix_command, aliases("p"))]
pub async fn play(
    ctx: Context<'_>,
    #[description = "Song name or URL (YouTube, SoundCloud, Spotify...)"]
    #[rest]
    query: String,
) -> Result<(), Error> {
    enqueue_and_play(ctx, &query, EnqueueMode::Back).await
}

/// Play a song immediately by skipping the current song
#[poise::command(slash_command, prefix_command, aliases("ps"))]
pub async fn playskip(
    ctx: Context<'_>,
    #[description = "Song name or URL"]
    #[rest]
    query: String,
) -> Result<(), Error> {
    enqueue_and_play(ctx, &query, EnqueueMode::SkipNow).await
}

/// Add a song or playlist to the top of the queue
#[poise::command(slash_command, prefix_command, aliases("pt"))]
pub async fn playtop(
    ctx: Context<'_>,
    #[description = "Song name or URL"]
    #[rest]
    query: String,
) -> Result<(), Error> {
    enqueue_and_play(ctx, &query, EnqueueMode::Top).await
}

async fn enqueue_and_play(ctx: Context<'_>, query: &str, mode: EnqueueMode) -> Result<(), Error> {
    let (guild_id, user_vc) = match require_guild_and_voice(ctx, false) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    ctx.defer().await?;

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    if songbird.get(guild_id).is_none() {
        if let Err(err) = songbird.join(guild_id, user_vc).await {
            return reply_error(ctx, format!("Failed to join voice channel: {err}")).await;
        }
    }

    let state = ctx.data();
    let resolved = match resolve_query(
        &state.http,
        &state.config.player.yt_dlp_path,
        &state.config.player.yt_dlp_js_runtime,
        query,
        ctx.author().id,
        ctx.author().name.clone(),
        ctx.author().face(),
    )
    .await
    {
        Ok(r) => r,
        Err(err) => return reply_error(ctx, format!("{err}")).await,
    };

    let queue_arc = state.music.get_or_create_queue(guild_id);
    let mut should_start_now = None;

    match resolved {
        ResolveResult::Single(track) => {
            let summary = format!(
                "Added **[{} ({})]({})** to the queue.",
                track.title,
                track.formatted_duration(),
                track.webpage_url
            );
            {
                let mut q = queue_arc.lock().await;
                q.text_channel = Some(ctx.channel_id());
                match mode {
                    EnqueueMode::SkipNow => {
                        if let Some(prev) = q.current.take() {
                            q.previous.push(prev);
                        }
                        should_start_now = Some(track);
                    }
                    EnqueueMode::Top => {
                        if q.current.is_none() {
                            should_start_now = Some(track);
                        } else {
                            q.upcoming.push_front(track);
                        }
                    }
                    EnqueueMode::Back => {
                        if q.current.is_none() {
                            should_start_now = Some(track);
                        } else {
                            q.upcoming.push_back(track);
                        }
                    }
                }
            }
            reply_embed(ctx, summary).await?;
        }
        ResolveResult::Playlist { title, mut tracks } => {
            let count = tracks.len();
            {
                let mut q = queue_arc.lock().await;
                q.text_channel = Some(ctx.channel_id());
                match mode {
                    EnqueueMode::SkipNow => {
                        if let Some(prev) = q.current.take() {
                            q.previous.push(prev);
                        }
                        let first = tracks.remove(0);
                        for t in tracks.into_iter().rev() {
                            q.upcoming.push_front(t);
                        }
                        should_start_now = Some(first);
                    }
                    EnqueueMode::Top => {
                        if q.current.is_none() {
                            let first = tracks.remove(0);
                            for t in tracks.into_iter().rev() {
                                q.upcoming.push_front(t);
                            }
                            should_start_now = Some(first);
                        } else {
                            for t in tracks.into_iter().rev() {
                                q.upcoming.push_front(t);
                            }
                        }
                    }
                    EnqueueMode::Back => {
                        if q.current.is_none() {
                            let first = tracks.remove(0);
                            q.upcoming.extend(tracks);
                            should_start_now = Some(first);
                        } else {
                            q.upcoming.extend(tracks);
                        }
                    }
                }
            }
            reply_embed(
                ctx,
                format!("Added playlist **{title}** (`{count}` songs) to the queue."),
            )
            .await?;
        }
    }

    if let Some(track) = should_start_now {
        if let Err(err) = state
            .music
            .start_track(
                Arc::clone(&ctx.serenity_context().http),
                songbird,
                guild_id,
                track,
                Duration::ZERO,
                true,
                bot_info(ctx),
            )
            .await
        {
            let _ = ctx
                .channel_id()
                .say(
                    &ctx.serenity_context().http,
                    format!("Playback error: {err}"),
                )
                .await;
        }
    }

    Ok(())
}

/// Pause the currently playing song
#[poise::command(slash_command, prefix_command)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let mut q = queue_arc.lock().await;
    if q.current.is_none() {
        return reply_error(ctx, "Nothing is currently playing.").await;
    }
    if q.paused {
        return reply_error(ctx, "The song is already paused.").await;
    }
    let elapsed = q.current_position();
    if let Some(handle) = &q.track_handle {
        let _ = handle.pause();
    }
    q.paused = true;
    q.paused_elapsed = Some(elapsed);

    reply_embed(ctx, "Paused the current song.").await
}

/// Resume the paused song
#[poise::command(slash_command, prefix_command)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let mut q = queue_arc.lock().await;
    if !q.paused {
        return reply_error(ctx, "The song is not paused.").await;
    }
    if let Some(paused_at) = q.paused_elapsed.take() {
        q.seek_offset = paused_at;
        q.started_at = Some(std::time::Instant::now());
    }
    if let Some(handle) = &q.track_handle {
        let _ = handle.play();
    }
    q.paused = false;

    reply_embed(ctx, "Resumed the current song.").await
}

/// Stop playing and clear the queue
#[poise::command(slash_command, prefix_command)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    if let Some(queue_arc) = ctx.data().music.get_queue(guild_id) {
        let mut q = queue_arc.lock().await;
        q.clear_all();
    }

    if ctx.data().config.player.leave_on_stop {
        let songbird = songbird::get(ctx.serenity_context())
            .await
            .expect("Songbird must be registered");
        let _ = songbird.remove(guild_id).await;
        ctx.data().music.queues.remove(&guild_id);
    }

    reply_embed(ctx, "Stopped playing and cleared the queue.").await
}

/// Skip to the next song in the queue
#[poise::command(slash_command, prefix_command, aliases("s", "next"))]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    ctx.defer().await?;
    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    match ctx
        .data()
        .music
        .advance_queue(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            true,
            bot_info(ctx),
        )
        .await
    {
        Ok(Some(track)) => reply_embed(ctx, format!("Skipped to **{}**.", track.title)).await,
        Ok(None) => reply_embed(ctx, "Skipped. No more songs in the queue.").await,
        Err(err) => reply_error(ctx, format!("{err}")).await,
    }
}

/// Jump directly to a song position in the queue (1-based)
#[poise::command(slash_command, prefix_command, aliases("jump"))]
pub async fn skipto(
    ctx: Context<'_>,
    #[description = "Song number in the queue (1, 2, 3...)"] position: usize,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    if position == 0 {
        return reply_error(ctx, "Position must be at least 1.").await;
    }

    ctx.defer().await?;
    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "The queue is empty.").await;
    };

    let target = {
        let mut q = queue_arc.lock().await;
        if position > q.upcoming.len() {
            return reply_error(
                ctx,
                format!("Invalid position. Queue only has {} upcoming song(s).", q.upcoming.len()),
            )
            .await;
        }
        if let Some(curr) = q.current.take() {
            q.previous.push(curr);
        }
        for _ in 0..(position - 1) {
            if let Some(skipped) = q.upcoming.pop_front() {
                q.previous.push(skipped);
            }
        }
        q.upcoming.pop_front()
    };

    let Some(track) = target else {
        return reply_error(ctx, "Could not find target song.").await;
    };

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    ctx.data()
        .music
        .start_track(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            track.clone(),
            Duration::ZERO,
            true,
            bot_info(ctx),
        )
        .await?;

    reply_embed(ctx, format!("Jumped to **#{position}: {}**.", track.title)).await
}

/// Play the previous song from history
#[poise::command(slash_command, prefix_command, aliases("prev", "back"))]
pub async fn previous(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    ctx.defer().await?;
    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    match ctx
        .data()
        .music
        .play_previous(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            bot_info(ctx),
        )
        .await
    {
        Ok(track) => reply_embed(ctx, format!("Playing previous song: **{}**.", track.title)).await,
        Err(err) => reply_error(ctx, format!("{err}")).await,
    }
}

/// Join your current voice channel
#[poise::command(slash_command, prefix_command)]
pub async fn join(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, user_vc) = match require_guild_and_voice(ctx, false) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    if let Err(err) = songbird.join(guild_id, user_vc).await {
        return reply_error(ctx, format!("Failed to join voice channel: {err}")).await;
    }

    let queue_arc = ctx.data().music.get_or_create_queue(guild_id);
    queue_arc.lock().await.text_channel = Some(ctx.channel_id());

    reply_embed(ctx, format!("Joined <#{user_vc}>.")).await
}

/// Leave the voice channel and clear the queue
#[poise::command(slash_command, prefix_command, aliases("dc", "disconnect"))]
pub async fn leave(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    if let Some(queue_arc) = ctx.data().music.get_queue(guild_id) {
        queue_arc.lock().await.clear_all();
    }
    ctx.data().music.queues.remove(&guild_id);

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");
    let _ = songbird.remove(guild_id).await;

    reply_embed(ctx, "Left the voice channel.").await
}
