//! `forge`: runs the server, and calls its API for every other command.
//!
//! Every command but `serve` is an HTTP call through the client generated from
//! `openapi/forge.openapi.yaml` (in `forge-runner`), `forge agent` included. The CLI never opens
//! `forge.sqlite`.

use forge_runner::client;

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
    /// A PEM file with the CA that signed the server's TLS certificate, when it is not a public CA.
    #[arg(long, env = "FORGE_CA_CERT")]
    ca_cert: Option<std::path::PathBuf>,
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
        /// Revoke the `host` runner token and print a new one.
        #[arg(long)]
        rotate_host_runner_token: bool,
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
    /// Start, follow, answer and cancel runs.
    Run {
        #[command(subcommand)]
        command: RunCommand,
    },
    /// Run sessions on this machine, as the `host` runner or in containers (`--provider docker`).
    ///
    /// Reads FORGE_API, FORGE_RUNNER_TOKEN, FORGE_CA_CERT, FORGE_RUNNER_ALLOWED_EXECUTABLES
    /// (required: the programs sessions may start, comma-separated) and FORGE_AGENT_REPO_URL
    /// (default https://{host}/{owner}/{name}.git).
    Agent(forge_runner::RunnerArgs),
    /// Manage runner endpoints.
    Runner {
        #[command(subcommand)]
        command: RunnerCommand,
    },
}

#[derive(Subcommand)]
enum RunnerCommand {
    /// Bind a runner name to a provider and print a new token for it (putRunnerEndpoint).
    ///
    /// The token replaces the name's old token, and is printed only once. Give it to the runner
    /// as FORGE_RUNNER_TOKEN.
    Token {
        #[command(flatten)]
        api: Api,
        /// The runner name: the runner file's name without `.yaml`.
        name: String,
        /// How the runner for this name runs sessions.
        #[arg(long, value_parser = ["docker", "host"], default_value = "docker")]
        provider: String,
        /// The variable the runner reads the token from.
        #[arg(long)]
        token_env: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RunCommand {
    /// Start a run of the factory's blueprint (createRun).
    Start {
        #[command(flatten)]
        api: Api,
        /// What the run should do.
        intent: String,
        /// A deferred repository to prepare, as owner/name. Repeatable.
        #[arg(long = "repo")]
        repos: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// List recent runs (listRuns).
    List {
        #[command(flatten)]
        api: Api,
        #[arg(long)]
        json: bool,
    },
    /// Show a run: its visits, sessions and open gates (getRun).
    Show {
        #[command(flatten)]
        api: Api,
        run: String,
        #[arg(long)]
        json: bool,
    },
    /// Answer an open gate (answerGate).
    Answer {
        #[command(flatten)]
        api: Api,
        run: String,
        gate: String,
        answer: String,
    },
    /// Cancel a run (cancelRun).
    Cancel {
        #[command(flatten)]
        api: Api,
        run: String,
    },
    /// Print a session's log (getSessionLog).
    Log {
        #[command(flatten)]
        api: Api,
        session: String,
        /// Only chunks after this sequence number.
        #[arg(long)]
        after: Option<i64>,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_env("FORGE_LOG"))
        .with_writer(std::io::stderr)
        .init();
    // ring keeps the build free of a C toolchain; rustls marks it deprecated only because it
    // lacks post-quantum key exchange.
    forge_runner::install_tls_provider();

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
        Command::Serve {
            rotate_operator_token,
            rotate_host_runner_token,
        } => {
            let config = forge_core::server::Config::from_env()?;
            forge_core::server::serve(
                config,
                forge_core::server::ServeOptions {
                    rotate_operator_token,
                    rotate_host_runner_token,
                },
            )
            .await?;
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
        Command::Agent(args) => forge_runner::run(args, "forge agent").await,
        Command::Runner {
            command:
                RunnerCommand::Token {
                    api,
                    name,
                    provider,
                    token_env,
                    json,
                },
        } => {
            let mut req = serde_json::json!({ "provider": provider });
            if let Some(t) = token_env {
                req["tokenEnv"] = t.into();
            }
            let req: types::RunnerEndpointRequest = serde_json::from_value(req)?;
            let name: types::PutRunnerEndpointName = name
                .parse()
                .map_err(|e| anyhow::anyhow!("`{name}` is not a runner name: {e}"))?;
            let t = call(&api, |c| async move { c.put_runner_endpoint(&name, &req).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                if let Some(w) = &t.warning {
                    eprintln!("warning: {w}");
                }
                eprintln!(
                    "runner `{}` ({}): give this token to its runner as {}; it is not shown again",
                    t.name, t.provider, t.token_env
                );
                println!("{}", t.token);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Run { command } => run_command(command).await,
        Command::Inspect { api, json } => {
            let view = call(&api, |c| async move { c.get_factory(None, None).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                print_view(&view);
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn run_command(cmd: RunCommand) -> anyhow::Result<ExitCode> {
    let value = |v: &dyn erased::ToValue| v.to_value();
    match cmd {
        RunCommand::Start {
            api,
            intent,
            repos,
            json,
        } => {
            let mut repositories = Vec::new();
            for r in &repos {
                let (owner, name) = r.split_once('/').context("--repo takes owner/name")?;
                repositories.push(serde_json::json!({ "owner": owner, "name": name }));
            }
            let mut req = serde_json::json!({ "intent": intent });
            if !repositories.is_empty() {
                req["repositories"] = serde_json::Value::Array(repositories);
            }
            let req: types::CreateRunRequest = serde_json::from_value(req).context("build the request")?;
            let run = call(&api, |c| async move { c.create_run(&req).await }).await?;
            print_run(&value(&run), json);
        }
        RunCommand::List { api, json } => {
            let list = value(&call(&api, |c| async move { c.list_runs().await }).await?);
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for r in list["runs"].as_array().into_iter().flatten() {
                    println!(
                        "{}  {:<9} {:<12} {}",
                        r["id"].as_str().unwrap_or(""),
                        r["status"].as_str().unwrap_or(""),
                        r["stage"].as_str().unwrap_or("-"),
                        first_line(r["intent"].as_str().unwrap_or(""))
                    );
                }
            }
        }
        RunCommand::Show { api, run, json } => {
            let run = call(&api, |c| async move { c.get_run(&run).await }).await?;
            print_run(&value(&run), json);
        }
        RunCommand::Answer { api, run, gate, answer } => {
            let req: types::AnswerGateRequest =
                serde_json::from_value(serde_json::json!({ "answer": answer })).context("build the request")?;
            let run = call(&api, |c| async move { c.answer_gate(&run, &gate, &req).await }).await?;
            print_run(&value(&run), false);
        }
        RunCommand::Cancel { api, run } => {
            let run = call(&api, |c| async move { c.cancel_run(&run).await }).await?;
            print_run(&value(&run), false);
        }
        RunCommand::Log { api, session, after } => {
            let log = value(&call(&api, |c| async move { c.get_session_log(&session, after).await }).await?);
            for c in log["chunks"].as_array().into_iter().flatten() {
                print!("{}", c["text"].as_str().unwrap_or(""));
            }
            eprintln!(
                "(session {}, last {})",
                log["status"].as_str().unwrap_or(""),
                log["last"]
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

mod erased {
    pub trait ToValue {
        fn to_value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> ToValue for T {
        fn to_value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or_default()
        }
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

fn print_run(r: &serde_json::Value, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(r).unwrap_or_default());
        return;
    }
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    println!("run {}  {}", s(&r["id"]), s(&r["status"]));
    if let Some(reason) = r["reason"].as_str() {
        println!("  reason: {reason}");
    }
    println!("  intent: {}", first_line(&s(&r["intent"])));
    println!(
        "  budget: {}/{} stage visits, {} of {} minutes",
        r["budget"]["stageVisits"],
        r["budget"]["maxStageVisits"],
        r["budget"]["elapsedMinutes"],
        r["budget"]["maxWallClockMinutes"]
    );
    if let Some(pr) = r["pullRequest"].as_str() {
        println!("  pull request: {pr}");
    }
    for v in r["visits"].as_array().into_iter().flatten() {
        let next = v["next"].as_str().map(|n| format!(" -> {n}")).unwrap_or_default();
        println!(
            "  {:>3} {:<12} {:<14} {:<7} {}{}",
            v["seq"],
            s(&v["stage"]),
            s(&v["worker"]),
            s(&v["mode"]),
            s(&v["status"]),
            next
        );
    }
    for sess in r["sessions"].as_array().into_iter().flatten() {
        if matches!(sess["status"].as_str(), Some("ready" | "running")) {
            println!(
                "  session {} ({} on {}, attempt {}): {}",
                s(&sess["id"]),
                s(&sess["kind"]),
                s(&sess["stage"]),
                sess["attempt"],
                s(&sess["status"])
            );
        }
    }
    for g in r["openGates"].as_array().into_iter().flatten() {
        println!(
            "  open gate `{}` on {}: {}",
            s(&g["name"]),
            s(&g["stage"]),
            s(&g["prompt"])
        );
        println!(
            "    answer with: forge run answer {} {} \"<{}>\"",
            s(&r["id"]),
            s(&g["name"]),
            s(&g["outputs"])
        );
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
    let mut http = reqwest::Client::builder()
        .default_headers(headers)
        .user_agent(concat!("forge/", env!("CARGO_PKG_VERSION")));
    if let Some(path) = &api.ca_cert {
        let pem = std::fs::read(path).with_context(|| format!("read FORGE_CA_CERT {}", path.display()))?;
        for c in reqwest::Certificate::from_pem_bundle(&pem)
            .with_context(|| format!("{} holds no PEM certificate", path.display()))?
        {
            http = http.add_root_certificate(c);
        }
    }
    let http = http.build()?;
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
                401 if api.token.as_deref().is_some_and(|t| t.starts_with("forge_rn_")) => {
                    "; FORGE_TOKEN holds the runner token, which is only for `forge agent`"
                }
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
