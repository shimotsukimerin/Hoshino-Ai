use crate::commands::{bot_info, reply_embed, reply_error, require_guild_and_voice};
use crate::player::filters::is_valid_filter;
use crate::player::ytdlp::format_duration;
use crate::state::{Context, Error};
use std::sync::Arc;
use std::time::Duration;

/// Set the playback volume (0 - 150)
#[poise::command(slash_command, prefix_command, aliases("vol", "v"))]
pub async fn volume(
    ctx: Context<'_>,
    #[description = "Volume percentage (0 to 150)"]
    #[min = 0]
    #[max = 150]
    percent: u8,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let status = {
        let mut q = queue_arc.lock().await;
        q.volume = percent.clamp(0, 150);
        if let Some(handle) = &q.track_handle {
            let _ = handle.set_volume(q.volume as f32 / 100.0);
        }
        q.status_line()
    };

    reply_embed(ctx, format!("Volume set to `{percent}%`.\n\n{status}")).await
}

/// Seek to a specific timestamp in seconds
#[poise::command(slash_command, prefix_command)]
pub async fn seek(
    ctx: Context<'_>,
    #[description = "Target timestamp in seconds"] seconds: u64,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    ctx.defer().await?;
    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    let target = Duration::from_secs(seconds);
    match ctx
        .data()
        .music
        .restart_current_at(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            target,
            bot_info(ctx),
        )
        .await
    {
        Ok(()) => reply_embed(ctx, format!("Seeked to `{}`.", format_duration(target))).await,
        Err(err) => reply_error(ctx, format!("{err}")).await,
    }
}

/// Fast-forward the current song by N seconds (default: 10)
#[poise::command(slash_command, prefix_command, aliases("fw"))]
pub async fn forward(
    ctx: Context<'_>,
    #[description = "Seconds to skip forward (default: 10)"] seconds: Option<u64>,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    ctx.defer().await?;
    let delta = seconds.unwrap_or(10);
    let new_pos = {
        let q = queue_arc.lock().await;
        q.current_position() + Duration::from_secs(delta)
    };

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    match ctx
        .data()
        .music
        .restart_current_at(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            new_pos,
            bot_info(ctx),
        )
        .await
    {
        Ok(()) => {
            reply_embed(
                ctx,
                format!(
                    "Forwarded `{delta}s` (now at `{}`).",
                    format_duration(new_pos)
                ),
            )
            .await
        }
        Err(err) => reply_error(ctx, format!("{err}")).await,
    }
}

/// Rewind the current song by N seconds (default: 10)
#[poise::command(slash_command, prefix_command, aliases("bw", "rewind"))]
pub async fn backward(
    ctx: Context<'_>,
    #[description = "Seconds to rewind (default: 10)"] seconds: Option<u64>,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    ctx.defer().await?;
    let delta = seconds.unwrap_or(10);
    let new_pos = {
        let q = queue_arc.lock().await;
        q.current_position()
            .saturating_sub(Duration::from_secs(delta))
    };

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    match ctx
        .data()
        .music
        .restart_current_at(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            new_pos,
            bot_info(ctx),
        )
        .await
    {
        Ok(()) => {
            reply_embed(
                ctx,
                format!(
                    "Rewound `{delta}s` (now at `{}`).",
                    format_duration(new_pos)
                ),
            )
            .await
        }
        Err(err) => reply_error(ctx, format!("{err}")).await,
    }
}

#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum FilterChoice {
    #[name = "OFF (Clear All)"]
    Off,
    #[name = "3D"]
    ThreeD,
    #[name = "BassBoost"]
    BassBoost,
    #[name = "Earwax"]
    Earwax,
    #[name = "Echo"]
    Echo,
    #[name = "Flanger"]
    Flanger,
    #[name = "Gate"]
    Gate,
    #[name = "Haas"]
    Haas,
    #[name = "Karaoke"]
    Karaoke,
    #[name = "Mcompand"]
    Mcompand,
    #[name = "NightCore"]
    NightCore,
    #[name = "Phaser"]
    Phaser,
    #[name = "Reverse"]
    Reverse,
    #[name = "Surround"]
    Surround,
    #[name = "Tremolo"]
    Tremolo,
    #[name = "VaporWave"]
    VaporWave,
}

impl FilterChoice {
    fn as_id(self) -> &'static str {
        match self {
            FilterChoice::Off => "off",
            FilterChoice::ThreeD => "3d",
            FilterChoice::BassBoost => "bassboost",
            FilterChoice::Earwax => "earwax",
            FilterChoice::Echo => "echo",
            FilterChoice::Flanger => "flanger",
            FilterChoice::Gate => "gate",
            FilterChoice::Haas => "haas",
            FilterChoice::Karaoke => "karaoke",
            FilterChoice::Mcompand => "mcompand",
            FilterChoice::NightCore => "nightcore",
            FilterChoice::Phaser => "phaser",
            FilterChoice::Reverse => "reverse",
            FilterChoice::Surround => "surround",
            FilterChoice::Tremolo => "tremolo",
            FilterChoice::VaporWave => "vaporwave",
        }
    }
}

/// Toggle an FFmpeg audio filter on or off
#[poise::command(slash_command, prefix_command, aliases("filters"))]
pub async fn filter(
    ctx: Context<'_>,
    #[description = "Select an audio filter to toggle ON/OFF"] filter: FilterChoice,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    ctx.defer().await?;
    let filter_id = filter.as_id();
    let (pos, status, active_list) = {
        let mut q = queue_arc.lock().await;
        if filter_id == "off" {
            q.filters.clear();
        } else if is_valid_filter(filter_id) {
            if let Some(idx) = q.filters.iter().position(|f| f == filter_id) {
                q.filters.remove(idx);
            } else {
                q.filters.push(filter_id.to_string());
            }
        }
        let active = if q.filters.is_empty() {
            "OFF".to_string()
        } else {
            q.filters.join(", ")
        };
        (q.current_position(), q.status_line(), active)
    };

    let songbird = songbird::get(ctx.serenity_context())
        .await
        .expect("Songbird must be registered");

    if let Err(err) = ctx
        .data()
        .music
        .restart_current_at(
            Arc::clone(&ctx.serenity_context().http),
            songbird,
            guild_id,
            pos,
            bot_info(ctx),
        )
        .await
    {
        return reply_error(ctx, format!("Failed to apply filter: {err}")).await;
    }

    reply_embed(
        ctx,
        format!("**Current Filters:** `{active_list}`\n\n{status}"),
    )
    .await
}
