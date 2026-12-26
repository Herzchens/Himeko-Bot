use std::process::ExitCode;

use himeko_bot::cli::{self, Command};
use himeko_bot::config::Config;
use himeko_bot::gateway;

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&arguments) {
        Ok(command) => command,
        Err(refused) => {
            eprintln!("{refused}\n\n{}", cli::HELP);
            return ExitCode::from(2);
        }
    };
    let path = match command {
        Command::Help => {
            println!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("himeko-bot {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::CheckConfig { ref path } | Command::Run { ref path } => path,
    };
    let config = match Config::load(path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return ExitCode::from(3);
        }
    };
    if matches!(command, Command::CheckConfig { .. }) {
        println!("{}: valid", path.display());
        return ExitCode::SUCCESS;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    himeko_bot::ensure_crypto_provider();
    match gateway::run(&config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "stopped");
            ExitCode::FAILURE
        }
    }
}
