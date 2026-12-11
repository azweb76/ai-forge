//! `forge`: runs the server, and calls its API for every other command.
//!
//! Every command but `serve` is an HTTP call through the client generated from
//! `openapi/forge.openapi.yaml`. The CLI never opens `forge.sqlite`.

mod client {
    #![allow(clippy::all, dead_code, unused_imports)]
    include!(concat!(env!("OUT_DIR"), "/client.rs"));
}

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use client::types;
use futures_util::TryStreamExt;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "forge",
    version,
    about = "Forge Factory: a control plane for Open Factory Spec v0.1"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct Api {
    /// Base URL of `forge serve`.
    #[arg(long, env = "FORGE_API", default_value = "http://127.0.0.1:8740")]
    api: String,
    /// Operator token, as `forge serve` printed it on first start.
    #[arg(long, env = "FORGE_TOKEN", hide_env_values = true)]
    token: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the API for the factory tree in FORGE_FACTORY.
    ///
    /// Reads FORGE_LISTEN (default 127.0.0.1:8740), FORGE_API, FORGE_DB (default
    /// ./forge.sqlite), FORGE_FACTORY (default .), FORGE_TLS_CERT and FORGE_TLS_KEY.
    Serve {
        /// Revoke every operator token and print a new one.
        #[arg(long)]
        rotate_operator_token: bool,
    },
    /// Validate the factory tree the server reads (validateFactory).
    Validate {
        #[command(flatten)]
        api: Api,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List the factory's resources and the phase that executes each (getFactory).
    Inspect {
        #[command(flatten)]
        api: Api,
        /// Print the view as JSON.
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_env("FORGE_LOG"))
        .with_writer(std::io::stderr)
        .init();
    // ring keeps the build free of a C toolchain; rustls marks it deprecated only because it
    // lacks post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let cli = Cli::parse();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    match rt.block_on(run(cli)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("forge: {e:#}");
            ExitCode::from(2)
        }
    }
}

async fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    match cli.command {
        Command::Serve { rotate_operator_token } => {
            let config = forge_core::server::Config::from_env()?;
            forge_core::server::serve(config, forge_core::server::ServeOptions { rotate_operator_token }).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Validate { api, json } => {
            let report = call(&api, |c| async move { c.validate_factory().await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_report(&report);
            }
            Ok(if report.valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Command::Inspect { api, json } => {
            let view = call(&api, |c| async move { c.get_factory().await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                print_view(&view);
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn client(api: &Api) -> anyhow::Result<client::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(token) = api.token.as_deref().filter(|t| !t.trim().is_empty()) {
        let mut v = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.trim()))
            .context("FORGE_TOKEN is not a valid header value")?;
        v.set_sensitive(true);
        headers.insert(reqwest::header::AUTHORIZATION, v);
    }
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .user_agent(concat!("forge/", env!("CARGO_PKG_VERSION")))
        .build()?;
    Ok(client::Client::new_with_client(api.api.trim_end_matches('/'), http))
}

/// Runs one operation and turns API errors into readable messages.
async fn call<T, F, Fut>(api: &Api, op: F) -> anyhow::Result<T>
where
    F: FnOnce(client::Client) -> Fut,
    Fut: std::future::Future<Output = Result<client::ResponseValue<T>, client::Error<client::ByteStream>>>,
{
    match op(client(api)?).await {
        Ok(v) => Ok(v.into_inner()),
        Err(client::Error::ErrorResponse(rv)) => {
            let status = rv.status();
            let body: Vec<u8> = rv
                .into_inner()
                .into_inner()
                .try_fold(Vec::new(), |mut acc, chunk| async move {
                    acc.extend_from_slice(&chunk);
                    Ok(acc)
                })
                .await
                .unwrap_or_default();
            let detail = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(str::to_string))
                .unwrap_or_default();
            let hint = match status.as_u16() {
                401 if api.token.is_none() => "; set FORGE_TOKEN to the operator token `forge serve` printed",
                401 => "; FORGE_TOKEN is not an active operator token",
                421 => "; FORGE_API must be the URL the server was started with",
                _ => "",
            };
            bail!("{} answered {status}: {detail}{hint}", api.api)
        }
        Err(client::Error::CommunicationError(e)) => {
            bail!("could not reach {}: {e}. Is `forge serve` running?", api.api)
        }
        Err(e) => bail!("{}: {e}", api.api),
    }
}

fn print_report(r: &types::ValidationReport) {
    for d in &r.diagnostics {
        let mut at = if d.file.is_empty() {
            "(tree)".to_string()
        } else {
            d.file.clone()
        };
        if let Some(line) = d.line {
            at.push_str(&format!(":{line}"));
            if let Some(col) = d.column {
                at.push_str(&format!(":{col}"));
            }
        }
        let pointer = if d.pointer.is_empty() {
            String::new()
        } else {
            format!(" [{}]", d.pointer)
        };
        println!("{at}: {} {}: {}{pointer}", d.severity, d.rule, d.message);
    }
    println!(
        "{}: {} error(s), {} warning(s), {} note(s)",
        if r.valid { "valid" } else { "invalid" },
        r.errors,
        r.warnings,
        r.notes
    );
}

fn print_view(v: &types::FactoryView) {
    if let Some(f) = &v.factory {
        println!("factory {}  ({})", f.name, phase(&f.execution));
    }
    let groups: Vec<(&str, Vec<(String, &types::Execution)>)> = vec![
        (
            "workers",
            v.workers.iter().map(|w| (w.resource.clone(), &w.execution)).collect(),
        ),
        (
            "stages",
            v.stages.iter().map(|s| (s.name.clone(), &s.execution)).collect(),
        ),
        (
            "gates",
            v.gates
                .iter()
                .map(|g| (format!("{}/{}", g.stage, g.name), &g.execution))
                .collect(),
        ),
        (
            "prompts",
            v.prompts.iter().map(|p| (p.resource.clone(), &p.execution)).collect(),
        ),
        (
            "runners",
            v.runners.iter().map(|r| (r.resource.clone(), &r.execution)).collect(),
        ),
        (
            "skills",
            v.skills.iter().map(|s| (s.resource.clone(), &s.execution)).collect(),
        ),
        (
            "automations",
            v.automations
                .iter()
                .map(|a| (a.resource.clone(), &a.execution))
                .collect(),
        ),
        (
            "webhooks",
            v.webhooks.iter().map(|w| (w.resource.clone(), &w.execution)).collect(),
        ),
        (
            "scorers",
            v.scorers.iter().map(|s| (s.resource.clone(), &s.execution)).collect(),
        ),
        (
            "benchmarks",
            v.benchmarks
                .iter()
                .map(|b| (b.resource.clone(), &b.execution))
                .collect(),
        ),
    ];
    for (kind, items) in groups {
        if items.is_empty() {
            continue;
        }
        println!("{kind}:");
        for (name, exec) in items {
            println!("  {name}  ({})", phase(exec));
        }
    }
    println!(
        "server phase {}; {} error(s), {} warning(s), {} note(s)",
        v.server_phase, v.errors, v.warnings, v.notes
    );
}

fn phase(e: &types::Execution) -> String {
    if e.active {
        format!("phase {}, active", e.phase)
    } else {
        format!("phase {}, not active yet", e.phase)
    }
}
