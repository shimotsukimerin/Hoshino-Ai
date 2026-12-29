use crate::commands::{reply_embed, reply_error, require_guild_and_voice};
use crate::player::queue::RepeatMode;
use crate::state::{Context, Error};
use poise::serenity_prelude::{
    ButtonStyle, ComponentInteractionCollector, CreateActionRow, CreateButton, CreateEmbed,
    CreateEmbedFooter, CreateInteractionResponse, CreateInteractionResponseMessage,
};
use poise::CreateReply;
use rand::seq::SliceRandom;
use std::time::Duration;

/// Show the current server music queue (with pagination)
#[poise::command(slash_command, prefix_command, aliases("q"))]
pub async fn queue(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "The queue is empty.").await;
    };

    let (lines, status) = {
        let q = queue_arc.lock().await;
        let mut lines = Vec::new();
        if let Some(curr) = &q.current {
            lines.push(format!(
                "**Playing:** [{}]({}) (`{}`) - <@{}>",
                curr.title,
                curr.webpage_url,
                curr.formatted_duration(),
                curr.requester_id
            ));
        }
        for (idx, t) in q.upcoming.iter().enumerate() {
            lines.push(format!(
                "**{}.** [{}]({}) (`{}`) - <@{}>",
                idx + 1,
                t.title,
                t.webpage_url,
                t.formatted_duration(),
                t.requester_id
            ));
        }
        (lines, q.status_line())
    };

    if lines.is_empty() {
        return reply_error(ctx, "The queue is empty.").await;
    }

    let guild_name = ctx
        .guild()
        .map(|g| g.name.clone())
        .unwrap_or_else(|| "Server".to_string());

    let page_size = 15;
    let total_pages = lines.len().div_ceil(page_size);
    let mut current_page = 0usize;

    let build_embed = |page: usize| {
        let start = page * page_size;
        let end = (start + page_size).min(lines.len());
        CreateEmbed::new()
            .colour(ctx.data().config.main_colour())
            .title(format!("{guild_name}'s Queue [{}/{total_pages}]", page + 1))
            .description(format!("{}\n\n{status}", lines[start..end].join("\n")))
            .footer(
                CreateEmbedFooter::new(format!("Commanded by {}", ctx.author().name))
                    .icon_url(ctx.author().face()),
            )
    };

    let build_buttons = |page: usize| {
        CreateActionRow::Buttons(vec![
            CreateButton::new("q:first")
                .label("First")
                .style(ButtonStyle::Secondary)
                .disabled(page == 0),
            CreateButton::new("q:prev")
                .label("Previous")
                .style(ButtonStyle::Secondary)
                .disabled(page == 0),
            CreateButton::new("q:next")
                .label("Next")
                .style(ButtonStyle::Secondary)
                .disabled(page + 1 >= total_pages),
            CreateButton::new("q:last")
                .label("Last")
                .style(ButtonStyle::Secondary)
                .disabled(page + 1 >= total_pages),
        ])
    };

    let handle = ctx
        .send(
            CreateReply::default()
                .embed(build_embed(0))
                .components(vec![build_buttons(0)]),
        )
        .await?;

    if total_pages <= 1 {
        return Ok(());
    }

    let msg = handle.message().await?;
    while let Some(press) = ComponentInteractionCollector::new(ctx.serenity_context())
        .message_id(msg.id)
        .author_id(ctx.author().id)
        .timeout(Duration::from_secs(60))
        .await
    {
        match press.data.custom_id.as_str() {
            "q:first" => current_page = 0,
            "q:prev" => current_page = current_page.saturating_sub(1),
            "q:next" => current_page = (current_page + 1).min(total_pages - 1),
            "q:last" => current_page = total_pages - 1,
            _ => continue,
        }

        let _ = press
            .create_response(
                &ctx.serenity_context().http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(build_embed(current_page))
                        .components(vec![build_buttons(current_page)]),
                ),
            )
            .await;
    }

    let _ = handle
        .edit(
            ctx,
            CreateReply::default()
                .embed(build_embed(current_page))
                .components(vec![]),
        )
        .await;

    Ok(())
}

/// Show details and progress bar of the currently playing song
#[poise::command(slash_command, prefix_command, aliases("np"))]
pub async fn nowplaying(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let q = queue_arc.lock().await;
    let Some(track) = &q.current else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let mut embed = CreateEmbed::new()
        .colour(ctx.data().config.main_colour())
        .title("Now Playing")
        .description(format!(
            "**[{}]({})**\n\n{}\n\n{}",
            track.title,
            track.webpage_url,
            q.progress_bar(16),
            q.status_line()
        ))
        .footer(
            CreateEmbedFooter::new(format!("Requested by {}", track.requester_name))
                .icon_url(&track.requester_avatar),
        );

    if let Some(thumb) = &track.thumbnail {
        embed = embed.thumbnail(thumb);
    }

    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}

/// Shuffle the upcoming songs in the queue
#[poise::command(slash_command, prefix_command)]
pub async fn shuffle(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "The queue is empty.").await;
    };

    let mut q = queue_arc.lock().await;
    if q.upcoming.len() < 2 {
        return reply_error(ctx, "Need at least 2 upcoming songs to shuffle.").await;
    }

    let mut vec: Vec<_> = q.upcoming.drain(..).collect();
    vec.shuffle(&mut rand::thread_rng());
    q.upcoming.extend(vec);

    reply_embed(ctx, "Shuffled the queue.").await
}

#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum LoopChoice {
    #[name = "OFF"]
    Off,
    #[name = "This Song"]
    Song,
    #[name = "All Queue"]
    Queue,
}

/// Set loop mode (off, song, or queue)
#[poise::command(slash_command, prefix_command, rename = "loop", aliases("repeat"))]
pub async fn loop_cmd(
    ctx: Context<'_>,
    #[description = "Loop mode: off, song, or queue"] mode: LoopChoice,
) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let (label, status) = {
        let mut q = queue_arc.lock().await;
        q.repeat_mode = match mode {
            LoopChoice::Off => RepeatMode::Off,
            LoopChoice::Song => RepeatMode::Song,
            LoopChoice::Queue => RepeatMode::Queue,
        };
        (q.repeat_mode.label(), q.status_line())
    };

    reply_embed(ctx, format!("Loop mode changed to `{label}`.\n\n{status}")).await
}

/// Toggle autoplay mode when the queue ends
#[poise::command(slash_command, prefix_command, aliases("ap"))]
pub async fn autoplay(ctx: Context<'_>) -> Result<(), Error> {
    let (guild_id, _) = match require_guild_and_voice(ctx, true) {
        Ok(v) => v,
        Err(e) => return reply_error(ctx, e.to_string()).await,
    };

    let Some(queue_arc) = ctx.data().music.get_queue(guild_id) else {
        return reply_error(ctx, "Nothing is currently playing.").await;
    };

    let (enabled, status) = {
        let mut q = queue_arc.lock().await;
        q.autoplay = !q.autoplay;
        (q.autoplay, q.status_line())
    };

    reply_embed(
        ctx,
        format!(
            "Autoplay is now `{}`.\n\n{status}",
            if enabled { "ON" } else { "OFF" }
        ),
    )
    .await
}
