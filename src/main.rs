mod commands;
mod config;
mod events;
mod player;
mod state;

use anyhow::{Context, Result};
use config::AppConfig;
use poise::serenity_prelude::{self as serenity, GatewayIntents};
use songbird::SerenityInit;
use state::AppState;
use tracing::{error, info};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "music_discord_bot=info,songbird=warn,poise=warn".into()),
        )
        .init();

    let cfg = AppConfig::load("config.toml")
        .context("Copy config.example.toml to config.toml and fill in your Discord token first")?;

    let token = cfg.discord.token.clone();
    let prefix = cfg.discord.prefix.clone();
    let state = AppState::new(cfg);

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all_commands(),
            prefix_options: poise::PrefixFrameworkOptions {
                prefix: Some(prefix),
                ..Default::default()
            },
            event_handler: |ctx, event, framework, data| {
                Box::pin(events::handle_event(ctx, event, framework, data))
            },
            on_error: |err| {
                Box::pin(async move {
                    error!("Command error: {err:?}");
                    if let Err(e) = poise::builtins::on_error(err).await {
                        error!("Error while handling error: {e}");
                    }
                })
            },
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            Box::pin(async move {
                info!("Registering global slash commands...");
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                info!("Slash commands registered.");
                Ok(state)
            })
        })
        .build();

    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT;

    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .register_songbird()
        .await
        .context("Failed to create Serenity client")?;

    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            info!("Shutting down gracefully...");
            shard_manager.shutdown_all().await;
        }
    });

    client
        .start()
        .await
        .context("Discord client exited with error")?;
    Ok(())
}
