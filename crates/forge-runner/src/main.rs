//! `forge-runner`: the runner on its own, for machines that do not need the rest of `forge`.
//! It takes the same options as `forge agent`.

use clap::Parser;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "forge-runner",
    version,
    about = "Claims Forge sessions and runs them on this machine or in containers"
)]
struct Cli {
    #[command(flatten)]
    args: forge_runner::RunnerArgs,
}

fn main() -> ExitCode {
    forge_runner::install_tls_provider();
    let cli = Cli::parse();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    match rt.block_on(forge_runner::run(cli.args, "forge-runner")) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("forge-runner: {e:#}");
            ExitCode::FAILURE
        }
    }
}
