pub mod audio;
pub mod playback;
pub mod queue_cmds;
pub mod utility;

use crate::player::manager::get_member_voice_channel;
use crate::state::{AppState, Context, Error};
use anyhow::{anyhow, Result};
use poise::serenity_prelude::{ChannelId, CreateEmbed, CreateEmbedFooter, GuildId, UserId};
use poise::CreateReply;

pub fn all_commands() -> Vec<poise::Command<AppState, Error>> {
    vec![
        playback::play(),
        playback::playskip(),
        playback::playtop(),
        playback::pause(),
        playback::resume(),
        playback::stop(),
        playback::skip(),
        playback::skipto(),
        playback::previous(),
        playback::join(),
        playback::leave(),
        queue_cmds::queue(),
        queue_cmds::nowplaying(),
        queue_cmds::shuffle(),
        queue_cmds::loop_cmd(),
        queue_cmds::autoplay(),
        audio::volume(),
        audio::seek(),
        audio::forward(),
        audio::backward(),
        audio::filter(),
        utility::lyrics(),
        utility::help(),
        utility::ping(),
    ]
}

pub fn bot_info(ctx: Context<'_>) -> (UserId, String, String) {
    let user = ctx.cache().current_user().clone();
    (user.id, user.name.clone(), user.face())
}

pub fn require_guild_and_voice(
    ctx: Context<'_>,
    require_bot_in_voice: bool,
) -> Result<(GuildId, ChannelId)> {
    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| anyhow!("This command can only be used inside a server."))?;

    let user_vc = get_member_voice_channel(ctx.serenity_context(), guild_id, ctx.author().id)
        .ok_or_else(|| anyhow!("You must join a voice channel first!"))?;

    let bot_id = ctx.cache().current_user().id;
    let bot_vc = get_member_voice_channel(ctx.serenity_context(), guild_id, bot_id);

    if require_bot_in_voice && bot_vc.is_none() {
        return Err(anyhow!("I'm not connected to any voice channel."));
    }

    if let Some(bvc) = bot_vc {
        if bvc != user_vc {
            return Err(anyhow!("You must be in the same voice channel as me!"));
        }
    }

    Ok((guild_id, user_vc))
}

pub async fn reply_embed(ctx: Context<'_>, description: impl Into<String>) -> Result<(), Error> {
    let embed = CreateEmbed::new()
        .colour(ctx.data().config.main_colour())
        .description(description.into())
        .footer(
            CreateEmbedFooter::new(format!("Commanded by {}", ctx.author().name))
                .icon_url(ctx.author().face()),
        );
    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}

pub async fn reply_error(ctx: Context<'_>, description: impl Into<String>) -> Result<(), Error> {
    let embed = CreateEmbed::new()
        .colour(ctx.data().config.error_colour())
        .description(description.into())
        .footer(
            CreateEmbedFooter::new(format!("Commanded by {}", ctx.author().name))
                .icon_url(ctx.author().face()),
        );
    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}
