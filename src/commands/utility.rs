#![allow(unreachable_code)] // poise::command macro emits unreachable_code with #[rest]

use crate::commands::{reply_error, require_guild_and_voice};
use crate::state::{Context, Error};
use poise::serenity_prelude::{
    CreateAttachment, CreateEmbed, CreateEmbedAuthor, CreateEmbedFooter,
};
use poise::CreateReply;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct LrcLibTrack {
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
}

/// Show lyrics for the currently playing song (or an optional song query) via LRCLIB
#[poise::command(slash_command, prefix_command, aliases("ly"))]
pub async fn lyrics(
    ctx: Context<'_>,
    #[description = "Optional song title to search (defaults to currently playing)"]
    #[rest]
    query: Option<String>,
) -> Result<(), Error> {
    ctx.defer().await?;

    let search_title = match query {
        Some(q) if !q.trim().is_empty() => q,
        _ => {
            let (guild_id, _) = match require_guild_and_voice(ctx, true) {
                Ok(v) => v,
                Err(e) => return reply_error(ctx, e.to_string()).await,
            };
            let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
                return reply_error(ctx, "Nothing is currently playing.").await;
            };
            let q = queue_arc.lock().await;
            match &q.current {
                Some(t) => clean_song_title(&t.title),
                None => return reply_error(ctx, "Nothing is currently playing.").await,
            }
        }
    };

    let resp = ctx
        .data()
        .http
        .get("https://lrclib.net/api/search")
        .header("User-Agent", "Music-Discord-Bot/0.1 (Rust)")
        .query(&[("q", search_title.as_str())])
        .send()
        .await;

    let Ok(resp) = resp else {
        return reply_error(ctx, "Failed to contact LRCLIB lyrics API.").await;
    };
    if !resp.status().is_success() {
        return reply_error(ctx, format!("Lyrics API returned status {}.", resp.status())).await;
    }

    let tracks: Vec<LrcLibTrack> = resp.json().await.unwrap_or_default();
    let found = tracks
        .into_iter()
        .find(|t| t.plain_lyrics.as_deref().map(|l| !l.trim().is_empty()).unwrap_or(false));

    let Some(track) = found else {
        return reply_error(ctx, format!("No lyrics found for **{search_title}**.")).await;
    };

    let lyrics_text = track.plain_lyrics.unwrap_or_default();
    let title = match (track.artist_name, track.track_name) {
        (Some(a), Some(t)) => format!("{a} - {t}"),
        (_, Some(t)) => t,
        _ => search_title,
    };

    if lyrics_text.chars().count() <= 4096 {
        let embed = CreateEmbed::new()
            .colour(ctx.data().config.main_colour())
            .title(format!("{title}'s Lyrics"))
            .description(lyrics_text)
            .footer(
                CreateEmbedFooter::new(format!("Source: LRCLIB | Commanded by {}", ctx.author().name))
                    .icon_url(ctx.author().face()),
            );
        ctx.send(CreateReply::default().embed(embed)).await?;
    } else {
        let file_content = format!("{title}\n\n{lyrics_text}");
        let attachment = CreateAttachment::bytes(file_content.into_bytes(), "lyrics.txt");
        ctx.send(
            CreateReply::default()
                .content(format!("Lyrics for **{title}** (attached as file):"))
                .attachment(attachment),
        )
        .await?;
    }

    Ok(())
}

fn clean_song_title(raw: &str) -> String {
    let mut s = raw.to_string();
    for noise in [
        "(Official Video)",
        "(Official Music Video)",
        "(Official Audio)",
        "[Official Video]",
        "[Official Audio]",
        "(Lyrics)",
        "[Lyrics]",
        "(MV)",
        "[MV]",
        "Official Video",
        "Official Audio",
    ] {
        s = s.replace(noise, "");
    }
    s.trim().to_string()
}

/// Show all music bot commands
#[poise::command(slash_command, prefix_command)]
pub async fn help(ctx: Context<'_>) -> Result<(), Error> {
    let prefix = &ctx.data().config.discord.prefix;
    let bot_user = ctx.cache().current_user().clone();

    let description = format!(
        "**🎵 Playback**\n\
         > `/play`, `/playskip`, `/playtop` (`{prefix}p`, `{prefix}ps`, `{prefix}pt`)\n\
         > `/pause`, `/resume`, `/stop`, `/skip`, `/skipto`, `/previous`, `/join`, `/leave`\n\n\
         **📜 Queue & Modes**\n\
         > `/queue` (`{prefix}q`), `/nowplaying` (`{prefix}np`), `/shuffle`, `/loop`, `/autoplay`\n\n\
         **🎛️ Audio & Filters**\n\
         > `/volume`, `/seek`, `/forward`, `/backward`, `/filter` *(15 FFmpeg filters)*\n\n\
         **🛠️ Utility**\n\
         > `/lyrics`, `/ping`, `/help`"
    );

    let embed = CreateEmbed::new()
        .colour(ctx.data().config.main_colour())
        .author(
            CreateEmbedAuthor::new(format!("{} Commands", bot_user.name))
                .icon_url(bot_user.face()),
        )
        .description(description);

    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}

/// Show bot latency and uptime
#[poise::command(slash_command, prefix_command)]
pub async fn ping(ctx: Context<'_>) -> Result<(), Error> {
    let bot_user = ctx.cache().current_user().clone();
    let started_unix = ctx.data().started_at.timestamp();
    let gateway_ping = ctx.ping().await.as_millis();

    let embed = CreateEmbed::new()
        .colour(ctx.data().config.main_colour())
        .author(CreateEmbedAuthor::new("Pong!").icon_url(bot_user.face()))
        .field("📡 Gateway Ping", format!("{gateway_ping}ms"), true)
        .field(
            "🎵 Active Queues",
            format!("{}", ctx.data().music.queues.len()),
            true,
        )
        .field(
            "⏳ Uptime",
            format!("<t:{started_unix}:D> | <t:{started_unix}:R>"),
            false,
        )
        .footer(
            CreateEmbedFooter::new(format!("Commanded by {}", ctx.author().name))
                .icon_url(ctx.author().face()),
        );

    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}
