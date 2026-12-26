//! The connection to Discord.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serenity::all::{
    Client, Command, CommandInteraction, Context, CreateCommand, CreateInteractionResponse,
    CreateInteractionResponseMessage, EditInteractionResponse, EventHandler, GatewayIntents,
    Interaction, Ready, ShardId, ShardManager,
};
use serenity::async_trait;
use songbird::SerenityInit;

use crate::config::Config;

#[derive(Default)]
struct Handler {
    /// Exists only once the client has been built.
    shards: OnceLock<Arc<ShardManager>>,
}

impl Handler {
    async fn heartbeat(&self, shard: ShardId) -> Option<Duration> {
        let runners = self.shards.get()?.runners.lock().await;
        runners.get(&shard)?.latency
    }
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, context: Context, ready: Ready) {
        let ping = CreateCommand::new("ping").description("Measure the connection to Discord");
        match Command::set_global_commands(&context.http, vec![ping]).await {
            Ok(_) => tracing::info!(guilds = ready.guilds.len(), "connected"),
            Err(error) => tracing::error!(%error, "cannot register the commands"),
        }
    }

    async fn interaction_create(&self, context: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction
            && command.data.name == "ping"
            && let Err(error) =
                ping(&context, &command, self.heartbeat(context.shard_id).await).await
        {
            tracing::warn!(%error, "cannot answer");
        }
    }
}

async fn ping(
    context: &Context,
    command: &CommandInteraction,
    heartbeat: Option<Duration>,
) -> serenity::Result<()> {
    let sent = Instant::now();
    let waiting = CreateInteractionResponseMessage::new().content("...");
    command
        .create_response(&context.http, CreateInteractionResponse::Message(waiting))
        .await?;
    let rest = sent.elapsed();
    let text = measured(heartbeat, rest);
    command
        .edit_response(&context.http, EditInteractionResponse::new().content(text))
        .await?;
    Ok(())
}

fn measured(heartbeat: Option<Duration>, rest: Duration) -> String {
    // Discord answers the first heartbeat only some time after connecting.
    let heartbeat = heartbeat.map_or_else(
        || "n/a".to_owned(),
        |time| format!("{} ms", time.as_millis()),
    );
    format!(
        "Gateway heartbeat: {heartbeat}\nREST round trip: {} ms",
        rest.as_millis()
    )
}

/// Runs until the process is asked to stop or the connection fails for good.
pub async fn run(config: &Config) -> serenity::Result<()> {
    let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;
    let handler = Arc::new(Handler::default());
    let mut client = Client::builder(config.bot.token.expose(), intents)
        .event_handler_arc(handler.clone())
        .register_songbird()
        .await?;
    let shards = client.shard_manager.clone();
    let _ = handler.shards.set(shards.clone());
    tokio::spawn(async move {
        stop_requested().await;
        tracing::info!("stopping");
        shards.shutdown_all().await;
    });
    client.start_autosharded().await
}

async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => return,
                _ = tokio::signal::ctrl_c() => return,
            }
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heartbeat_that_was_not_measured_is_not_made_up() {
        let rest = Duration::from_millis(87);
        assert_eq!(
            measured(None, rest),
            "Gateway heartbeat: n/a\nREST round trip: 87 ms"
        );
        assert!(measured(Some(Duration::from_millis(41)), rest).contains("41 ms"));
    }
}
