use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use himeko_bot::app::{App, Snapshot};
use himeko_bot::cli::{self, Command};
use himeko_bot::config::Config;
use himeko_bot::{gateway, import, logging};
use himeko_store::Store;

async fn take_over(from: &Path, path: &Path) -> Result<String, import::Error> {
    let old = std::fs::read_to_string(from).map_err(himeko_bot::config::Error::Read)?;
    let plan = import::plan(&old)?;
    let store = Store::open(&Config::parse(&plan.config)?.storage.database).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    import::apply(&plan, path, &store, i64::try_from(now).unwrap_or(i64::MAX)).await?;
    store.close().await?;
    Ok(plan.report)
}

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
    if let Command::Import { from, path } = &command {
        return match take_over(from, path).await {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}: {error}", from.display());
                ExitCode::from(3)
            }
        };
    }
    let path = match command {
        Command::Help => {
            println!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("himeko-bot {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::CheckConfig { ref path }
        | Command::Run { ref path }
        | Command::Import { ref path, .. } => path,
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

    himeko_bot::ensure_crypto_provider();
    let config = Arc::new(Snapshot::new(config));
    logging::start(Arc::clone(&config));
    tracing::info!(target: logging::EVENTS, version = env!("CARGO_PKG_VERSION"), "starting");
    let result = serve(config, path.clone()).await;
    if result.is_ok() {
        tracing::info!(target: logging::EVENTS, "stopped as asked");
    }
    if let Err(error) = &result {
        tracing::error!(%error, "stopped");
    }
    logging::flush().await;
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

async fn serve(
    config: Arc<Snapshot<Config>>,
    path: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open(&config.get().storage.database).await?;
    store.check().await?;
    let app = Arc::new(App::new(config, path, store).await?);
    tokio::spawn(gateway::keep_backups(Arc::clone(&app)));
    gateway::run(Arc::clone(&app)).await?;
    app.store.close().await?;
    Ok(())
}
