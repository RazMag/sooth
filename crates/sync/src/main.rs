use std::process::ExitCode;

use sync::{Outcome, Settings, Sync, ThisMachine};
use tokio::signal::unix::{SignalKind, signal};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // Git runs this program again to ask for the login.
    if let Some(question) = std::env::args().nth(1)
        && std::env::var_os("SOOTH_SYNC_ASKED").is_some()
    {
        return sync::Settings::answer(&question);
    }
    // The first process in a container isn't stopped by a signal unless it wants
    // to. What it leaves unfinished, the next run finishes.
    let Ok(mut stop) = signal(SignalKind::terminate()) else {
        eprintln!("can't listen for signals");
        return ExitCode::FAILURE;
    };
    tokio::select! {
        code = sync() => code,
        _ = stop.recv() => {
            eprintln!("stopped before the end");
            ExitCode::FAILURE
        }
    }
}

async fn sync() -> ExitCode {
    let settings = match Settings::from_env() {
        Ok(settings) => settings,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let machine = match ThisMachine::connect(&settings).await {
        Ok(machine) => machine,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    match Sync::new(settings, machine).run().await {
        Outcome::Done(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        // Whoever is told about failures knows this one already.
        Outcome::StillFailing(failure) => {
            println!("still the same problem: {failure}");
            ExitCode::SUCCESS
        }
        Outcome::Failed(failure) => {
            eprintln!("{failure}");
            ExitCode::FAILURE
        }
    }
}
