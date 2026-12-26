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
    about = "Forge Factory: a control plane for Open Factory Spec v0.2.0"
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
    /// Operator or admin token, as `forge serve` printed it on first start or `forge token create` made it.
    #[arg(long, env = "FORGE_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// A PEM file with the CA that signed the server's TLS certificate, when it is not a public CA.
    #[arg(long, env = "FORGE_CA_CERT")]
    ca_cert: Option<std::path::PathBuf>,
}

/// The API options plus the factory a factory-scoped command works on.
#[derive(clap::Args)]
struct FactoryApi {
    #[command(flatten)]
    api: Api,
    /// The factory's id. With neither this nor FORGE_FACTORY_ID, the only factory the token sees.
    #[arg(long, env = "FORGE_FACTORY_ID")]
    factory: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the API for every factory in the database.
    ///
    /// Reads FORGE_LISTEN (default 127.0.0.1:8740), FORGE_API, FORGE_DB (default
    /// ./forge.sqlite), FORGE_FACTORY (optional: the directory of the factory `default`; with
    /// neither it nor a factory in the database, the working directory when it holds a
    /// factory.yaml), FORGE_TLS_CERT and FORGE_TLS_KEY.
    ///
    /// On a loopback address it also runs the runners a factory needs, in this process: a host
    /// runner for the `host` endpoint of every factory, and, when Docker is running, a docker
    /// runner for every Linux runner file. They may start the programs in
    /// FORGE_RUNNER_ALLOWED_EXECUTABLES, or else the program of each executor.
    Serve {
        /// Allow tokenless local admin access on a loopback listener.
        #[arg(long)]
        no_auth: bool,
        /// Run the runners in this process: `auto` (on a loopback address), `on`, or `off`.
        #[arg(long, env = "FORGE_LOCAL_RUNNERS", value_parser = ["auto", "on", "off"], default_value = "auto")]
        local_runners: String,
        /// Revoke every admin token and print a new one.
        #[arg(long, alias = "rotate-operator-token")]
        rotate_admin_token: bool,
        /// Retired. Built-in runners manage their own credentials.
        #[arg(long)]
        rotate_host_runner_token: bool,
    },
    /// Validate a factory's tree (validateFactory).
    Validate {
        #[command(flatten)]
        api: FactoryApi,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List a factory's resources and the phase that executes each (getFactory).
    Inspect {
        #[command(flatten)]
        api: FactoryApi,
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
    /// List, add, change and remove factories (listFactories, putFactory, deleteFactory).
    Factory {
        #[command(subcommand)]
        command: FactoryCommand,
    },
    /// Make, list and revoke admin and operator tokens (admin token).
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// List, add and remove code hosts: where Forge pushes and opens pull requests (phase 10).
    CodeHost {
        #[command(subcommand)]
        command: CodeHostCommand,
    },
}

#[derive(Subcommand)]
enum CodeHostCommand {
    /// Every code host Forge knows (listCodeHosts).
    List {
        #[command(flatten)]
        api: Api,
        #[arg(long)]
        json: bool,
    },
    /// Add or replace a code host and check its credential (putCodeHost, admin token).
    ///
    /// Secrets are named, never given: `--app-key-secret FORGE_GITHUB_APP_KEY` names the
    /// environment variable of `forge serve` that holds the GitHub App's private key.
    Put {
        #[command(flatten)]
        api: Api,
        /// The host name, such as github.com or git.example.com.
        host: String,
        /// github, gitlab, bitbucket, gitea or git.
        #[arg(long)]
        kind: String,
        #[arg(long)]
        api_url: Option<String>,
        /// A clone URL template with {owner} and {name}.
        #[arg(long)]
        clone_url: Option<String>,
        /// The GitHub App's id.
        #[arg(long, requires = "app_key_secret")]
        app_id: Option<u64>,
        /// The environment variable that holds the GitHub App's private key (PEM).
        #[arg(long, requires = "app_id")]
        app_key_secret: Option<String>,
        /// The environment variable that holds the host token.
        #[arg(long)]
        token_secret: Option<String>,
        /// The environment variable that holds the bot user's token that opens pull requests from forks.
        #[arg(long)]
        pull_request_user_secret: Option<String>,
        /// The organization, group or user forks go to.
        #[arg(long)]
        fork_namespace: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Remove a code host from the registry (deleteCodeHost, admin token).
    Delete {
        #[command(flatten)]
        api: Api,
        host: String,
    },
}

#[derive(Subcommand)]
enum RunnerCommand {
    /// Print a new runner token.
    ///
    /// `forge runner token <name> --factory <id>` binds a runner name in one factory to a
    /// provider and prints a token for that endpoint (putRunnerEndpoint); it replaces the
    /// endpoint's old token. With --keep-token it changes the endpoint and keeps its token, so a
    /// running machine keeps working. `forge runner token --shared <factory/name>...` prints one token for
    /// several shared endpoints (createRunnerToken, admin token). Tokens are printed only once.
    /// Give one to the runner as FORGE_RUNNER_TOKEN.
    Token {
        #[command(flatten)]
        api: FactoryApi,
        /// The runner name (the runner file's name without `.yaml`), or with --shared, endpoints
        /// as factory/name.
        #[arg(required = true)]
        names: Vec<String>,
        /// Make one token for the listed shared endpoints.
        #[arg(long)]
        shared: bool,
        /// Mark the endpoint shared, so runners that also serve other factories may claim its sessions.
        #[arg(long, conflicts_with_all = ["no_share", "shared"])]
        share: bool,
        /// Mark the endpoint not shared, and take it out of every shared token.
        #[arg(long, conflicts_with = "shared")]
        no_share: bool,
        /// How the runner for this name runs sessions.
        #[arg(long, value_parser = ["docker", "host"], default_value = "docker")]
        provider: String,
        /// The variable the runner reads the token from.
        #[arg(long)]
        token_env: Option<String>,
        /// Change the endpoint and keep its token; a token is printed only if it had none.
        #[arg(long, conflicts_with = "shared")]
        keep_token: bool,
        #[arg(long)]
        json: bool,
    },
    /// List the active shared runner tokens by id, never the tokens (listRunnerTokens, admin token).
    Tokens {
        #[command(flatten)]
        api: Api,
        #[arg(long)]
        json: bool,
    },
    /// Revoke a shared runner token by its id, as `forge runner tokens` shows it
    /// (revokeRunnerToken, admin token).
    Revoke {
        #[command(flatten)]
        api: Api,
        id: String,
    },
}

#[derive(Subcommand)]
enum FactoryCommand {
    /// List the factories the token sees (listFactories).
    List {
        #[command(flatten)]
        api: Api,
        /// Add each factory's health and the reasons for it, as the console's Fleet page shows.
        #[arg(long)]
        status: bool,
        #[arg(long)]
        json: bool,
    },
    /// Add a factory whose tree is a directory on the server's host (putFactory, admin token).
    Add {
        #[command(flatten)]
        api: Api,
        /// The new factory's id: lower-case letters, digits and `-`.
        id: String,
        /// Import an existing directory. Without a path, Forge creates factories/<id>.
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Change a factory's directory, or enable it again (putFactory, admin token).
    Set {
        #[command(flatten)]
        api: Api,
        id: String,
        /// The factory's new directory.
        #[arg(long)]
        path: Option<String>,
        /// Enable the factory.
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        /// Disable the factory: no new runs; runs in progress finish.
        #[arg(long)]
        disable: bool,
        #[arg(long)]
        json: bool,
    },
    /// Disable a factory: no new runs; runs in progress finish (putFactory, admin token).
    Disable {
        #[command(flatten)]
        api: Api,
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a factory once no run is in progress; its history stays (deleteFactory, admin token).
    Remove {
        #[command(flatten)]
        api: Api,
        id: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Make an operator token for some factories, or an admin token (createOperatorToken).
    Create {
        #[command(flatten)]
        api: Api,
        /// A factory the token reaches. Repeatable.
        #[arg(long = "factory", required_unless_present = "admin")]
        factories: Vec<String>,
        /// Make an admin token, which reaches every factory and the admin operations.
        #[arg(long, conflicts_with = "factories")]
        admin: bool,
        #[arg(long)]
        json: bool,
    },
    /// List the active admin and operator tokens, by id (listOperatorTokens).
    List {
        #[command(flatten)]
        api: Api,
        #[arg(long)]
        json: bool,
    },
    /// Revoke a token by its id, as `forge token list` shows it (revokeOperatorToken).
    Revoke {
        #[command(flatten)]
        api: Api,
        id: String,
    },
}

#[derive(Subcommand)]
enum RunCommand {
    /// Start a run of the factory's blueprint (createRun).
    Start {
        #[command(flatten)]
        api: FactoryApi,
        /// What the run should do.
        intent: String,
        /// A repository to prepare. Repeatable. A deferred one the factory lists, as
        /// owner/name; a listed repository can also be named by URL
        /// (https://github.com/someone/tool) or as host/owner/name.
        #[arg(long = "repo")]
        repos: Vec<String>,
        /// The branch the pull request targets, for every --repo. Defaults to each repository's
        /// default branch.
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List recent runs (listRuns).
    List {
        #[command(flatten)]
        api: FactoryApi,
        #[arg(long)]
        json: bool,
    },
    /// Show a run: its visits, sessions and open gates (getRun).
    Show {
        #[command(flatten)]
        api: FactoryApi,
        run: String,
        #[arg(long)]
        json: bool,
    },
    /// Answer an open gate (answerGate).
    Answer {
        #[command(flatten)]
        api: FactoryApi,
        run: String,
        gate: String,
        answer: String,
    },
    /// Cancel a run (cancelRun).
    Cancel {
        #[command(flatten)]
        api: FactoryApi,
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
            no_auth,
            local_runners,
            rotate_admin_token,
            rotate_host_runner_token,
        } => {
            let config = forge_core::server::Config::from_env()?;
            let local = match local_runners.as_str() {
                "on" => true,
                "off" => false,
                _ => config.listen.ip().is_loopback(),
            };
            forge_core::server::serve(
                config,
                forge_core::server::ServeOptions {
                    no_auth,
                    rotate_admin_token,
                    rotate_host_runner_token,
                    local_runners: local.then(|| {
                        Box::new(|r: forge_core::server::LocalRunners| {
                            tokio::spawn(start_local_runners(r));
                        }) as Box<dyn FnOnce(forge_core::server::LocalRunners) + Send>
                    }),
                },
            )
            .await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Validate { api, json } => {
            let (api, f) = factory(api).await?;
            let report = call(&api, |c| async move { c.validate_factory(&f).await }).await?;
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
            command: RunnerCommand::Tokens { api, json },
        } => {
            let list = call(&api, |c| async move { c.list_runner_tokens(None).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for t in &list.tokens {
                    let eps: Vec<String> = t
                        .endpoints
                        .iter()
                        .map(|e| format!("{}/{}", e.factory, e.name))
                        .collect();
                    println!("{}  {}  {}  {}", t.id, t.created_at, t.provider, eps.join(", "));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Runner {
            command: RunnerCommand::Revoke { api, id },
        } => {
            let id: types::RevokeRunnerTokenTokenId = id
                .parse()
                .map_err(|e| anyhow::anyhow!("`{id}` is not a token id: {e}"))?;
            let t = call(&api, |c| async move { c.revoke_runner_token(&id).await }).await?;
            eprintln!("revoked {}", t.id);
            Ok(ExitCode::SUCCESS)
        }
        Command::Runner {
            command:
                RunnerCommand::Token {
                    api,
                    names,
                    shared,
                    share,
                    no_share,
                    provider,
                    token_env,
                    keep_token,
                    json,
                },
        } => {
            if shared {
                let mut req = serde_json::json!({ "endpoints": names });
                if let Some(t) = token_env {
                    req["tokenEnv"] = t.into();
                }
                let req: types::RunnerTokenRequest = serde_json::from_value(req)?;
                let t = call(&api.api, |c| async move { c.create_runner_token(&req).await }).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&t)?);
                } else {
                    let eps: Vec<String> = t
                        .endpoints
                        .iter()
                        .map(|e| format!("{}/{}", e.factory, e.name))
                        .collect();
                    eprintln!(
                        "shared token {} for {} ({}): give it to the runner as {}; it is not shown again",
                        t.id,
                        eps.join(", "),
                        t.provider,
                        t.token_env
                    );
                    println!("{}", t.token);
                }
                return Ok(ExitCode::SUCCESS);
            }
            let [name] = names.as_slice() else {
                bail!("name one runner, or pass --shared with endpoints as factory/name");
            };
            if name.contains('/') {
                bail!("`{name}` names a factory; pass --factory and the runner name, or --shared for a shared token");
            }
            let name = name.clone();
            let (api, f) = factory(api).await?;
            let mut req = serde_json::json!({ "provider": provider, "rotateToken": !keep_token });
            if let Some(t) = token_env {
                req["tokenEnv"] = t.into();
            }
            if share || no_share {
                req["shared"] = share.into();
            }
            let req: types::RunnerEndpointRequest = serde_json::from_value(req)?;
            let name: types::PutRunnerEndpointName = name
                .parse()
                .map_err(|e| anyhow::anyhow!("`{name}` is not a runner name: {e}"))?;
            let t = call(&api, |c| async move { c.put_runner_endpoint(&f, &name, &req).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                if let Some(w) = &t.warning {
                    eprintln!("warning: {w}");
                }
                let what = format!(
                    "runner `{}/{}` ({}{})",
                    t.factory,
                    t.name,
                    t.provider,
                    if t.shared { ", shared" } else { "" }
                );
                match &t.token {
                    Some(token) => {
                        eprintln!(
                            "{what}: give this token to its runner as {}; it is not shown again",
                            t.token_env
                        );
                        println!("{token}");
                    }
                    None => eprintln!("{what}: updated; its runner keeps its token in {}", t.token_env),
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Factory { command } => factory_command(command).await,
        Command::Token { command } => token_command(command).await,
        Command::CodeHost { command } => code_host_command(command).await,
        Command::Run { command } => run_command(command).await,
        Command::Inspect { api, json } => {
            let (api, f) = factory(api).await?;
            let view = call(&api, |c| async move { c.get_factory(&f, None, None, None).await }).await?;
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
            base,
            json,
        } => {
            let mut repositories = Vec::new();
            for r in &repos {
                let mut t = repo_target(r)?;
                if let Some(b) = &base {
                    t["base"] = serde_json::json!(b);
                }
                repositories.push(t);
            }
            let mut req = serde_json::json!({ "intent": intent });
            if !repositories.is_empty() {
                req["repositories"] = serde_json::Value::Array(repositories);
            }
            let req: types::CreateRunRequest = serde_json::from_value(req).context("build the request")?;
            let (api, f) = factory(api).await?;
            let run = call(&api, |c| async move { c.create_run(&f, &req).await }).await?;
            print_run(&value(&run), json);
        }
        RunCommand::List { api, json } => {
            let (api, f) = factory(api).await?;
            let list = value(&call(&api, |c| async move { c.list_runs(&f, None, None, None, None).await }).await?);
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
            let (api, f) = factory(api).await?;
            let run = call(&api, |c| async move { c.get_run(&f, &run).await }).await?;
            print_run(&value(&run), json);
        }
        RunCommand::Answer { api, run, gate, answer } => {
            let req: types::AnswerGateRequest =
                serde_json::from_value(serde_json::json!({ "answer": answer })).context("build the request")?;
            let (api, f) = factory(api).await?;
            let run = call(&api, |c| async move { c.answer_gate(&f, &run, &gate, &req).await }).await?;
            print_run(&value(&run), false);
        }
        RunCommand::Cancel { api, run } => {
            let (api, f) = factory(api).await?;
            let run = call(&api, |c| async move { c.cancel_run(&f, &run).await }).await?;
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

/// How often a local runner registers again, to pick up new factories and runner files.
const LOCAL_REREGISTER: std::time::Duration = std::time::Duration::from_secs(15);

/// Starts the runners `forge serve` runs beside itself: `host` always, and `docker` when a
/// factory has a Linux runner file and Docker answers. A runner that cannot start says why and
/// leaves the server running.
async fn start_local_runners(r: forge_core::server::LocalRunners) {
    const PROGRAM: &str = "forge serve (local runner)";
    if r.allowed.is_empty() {
        eprintln!("{PROGRAM}: no executor names a program and FORGE_RUNNER_ALLOWED_EXECUTABLES is empty; not starting");
        return;
    }
    eprintln!(
        "{PROGRAM}: running sessions on this machine with [{}]; set FORGE_LOCAL_RUNNERS=off to serve without a worker",
        r.allowed.join(", ")
    );
    let host = local_runner_args(&r, "host");
    let (token, allowed) = (r.token.clone(), r.allowed.clone());
    tokio::spawn(async move {
        if let Err(e) = forge_runner::run_with(host, token, allowed, Some(LOCAL_REREGISTER), PROGRAM).await {
            eprintln!("{PROGRAM}: the host runner stopped: {e:#}");
        }
    });
    if !r.docker_runner_files {
        return;
    }
    let docker = local_runner_args(&r, "docker");
    let ok = tokio::process::Command::new(&docker.docker)
        .args(["version", "--format", "{{.Server.Version}}"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!(
            "{PROGRAM}: a factory has a Linux runner file, but Docker is not running; its sessions wait for a docker runner"
        );
        return;
    }
    if let Err(e) = forge_runner::run_with(docker, r.token, r.allowed, Some(LOCAL_REREGISTER), PROGRAM).await {
        eprintln!("{PROGRAM}: the docker runner stopped: {e:#}");
    }
}

fn local_runner_args(r: &forge_core::server::LocalRunners, provider: &str) -> forge_runner::RunnerArgs {
    #[derive(Parser)]
    struct Wrap {
        #[command(flatten)]
        args: forge_runner::RunnerArgs,
    }
    let workdir = r.workdir.join(provider);
    let mut argv: Vec<std::ffi::OsString> = vec!["forge-agent".into(), "--provider".into(), provider.into()];
    argv.extend(["--workdir".into(), workdir.into_os_string()]);
    if provider == "docker" {
        // The server binds every Linux runner file to the local token; the name is not used.
        argv.extend(["--name".into(), "local".into()]);
    }
    let mut args = Wrap::parse_from(argv).args;
    args.api = r.api.clone();
    args.token = Some(r.token.clone());
    args
}

/// The factory a command works on: `--factory`, FORGE_FACTORY_ID, or the only one the token sees.
async fn factory(fa: FactoryApi) -> anyhow::Result<(Api, String)> {
    if let Some(f) = fa.factory.filter(|f| !f.trim().is_empty()) {
        return Ok((fa.api, f.trim().to_string()));
    }
    let list = call(&fa.api, |c| async move { c.list_factories(None).await }).await?;
    match list.factories.as_slice() {
        [one] => Ok((fa.api, one.id.clone())),
        [] => bail!("the token sees no factory; add one with `forge factory add` (admin token)"),
        many => {
            let ids: Vec<&str> = many.iter().map(|f| f.id.as_str()).collect();
            bail!(
                "the token sees {} factories ({}); pass --factory or set FORGE_FACTORY_ID",
                ids.len(),
                ids.join(", ")
            )
        }
    }
}

fn print_factory(f: &types::FactoryRecord) {
    println!(
        "{:<20} {:<8} {}  ({})",
        f.id,
        if f.enabled { "enabled" } else { "disabled" },
        f.source,
        f.display_name
    );
}

/// A path that exists on this machine is sent as an absolute path; anything else as given,
/// since the server reads it on its own host.
fn source_path(p: &str) -> String {
    std::fs::canonicalize(p)
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.to_string())
}

async fn put_factory(
    api: &Api,
    id: &str,
    source: Option<String>,
    enabled: Option<bool>,
) -> anyhow::Result<types::FactoryRecord> {
    let mut req = serde_json::json!({});
    if let Some(source) = source {
        req["source"] = serde_json::json!(source);
    }
    if let Some(e) = enabled {
        req["enabled"] = e.into();
    }
    let req: types::FactoryRequest = serde_json::from_value(req).context("build the request")?;
    let id = id.to_string();
    call(api, |c| async move { c.put_factory(&id, &req).await }).await
}

async fn current_source(api: &Api, id: &str) -> anyhow::Result<String> {
    let list = call(api, |c| async move { c.list_factories(None).await }).await?;
    list.factories
        .iter()
        .find(|f| f.id == id)
        .map(|f| f.source.clone())
        .with_context(|| format!("the token sees no factory `{id}`"))
}

async fn factory_command(cmd: FactoryCommand) -> anyhow::Result<ExitCode> {
    let show = |f: &types::FactoryRecord, json: bool| {
        if json {
            println!("{}", serde_json::to_string_pretty(f).unwrap_or_default());
        } else {
            print_factory(f);
        }
    };
    match cmd {
        FactoryCommand::List { api, status, json } => {
            let q = status.then_some(types::ListFactoriesStatus::True);
            let list = call(&api, |c| async move { c.list_factories(q).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for f in &list.factories {
                    print_factory(f);
                    if let Some(h) = &f.status {
                        println!("{:<20} health: {}", "", h.health);
                        for r in &h.reasons {
                            println!("{:<20}   {} ({}): {}", "", r.level, r.code, r.message);
                        }
                    }
                }
            }
        }
        FactoryCommand::Add { api, id, path, json } => {
            let f = put_factory(&api, &id, path.map(|p| source_path(&p)), None).await?;
            show(&f, json);
        }
        FactoryCommand::Set {
            api,
            id,
            path,
            enable,
            disable,
            json,
        } => {
            let source = match path {
                Some(p) => source_path(&p),
                None => current_source(&api, &id).await?,
            };
            let enabled = if enable {
                Some(true)
            } else if disable {
                Some(false)
            } else {
                None
            };
            let f = put_factory(&api, &id, Some(source), enabled).await?;
            show(&f, json);
        }
        FactoryCommand::Disable { api, id, json } => {
            let source = current_source(&api, &id).await?;
            let f = put_factory(&api, &id, Some(source), Some(false)).await?;
            show(&f, json);
        }
        FactoryCommand::Remove { api, id, json } => {
            let f = call(&api, |c| async move { c.delete_factory(&id).await }).await?;
            show(&f, json);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_token(t: &types::OperatorTokenView) {
    let scope = if t.admin {
        "admin".to_string()
    } else {
        t.factories.join(", ")
    };
    println!("{}  {}  {}", t.id, t.created_at, scope);
}

async fn token_command(cmd: TokenCommand) -> anyhow::Result<ExitCode> {
    match cmd {
        TokenCommand::Create {
            api,
            factories,
            admin,
            json,
        } => {
            let req: types::OperatorTokenRequest =
                serde_json::from_value(serde_json::json!({ "admin": admin, "factories": factories }))
                    .context("build the request")?;
            let t = call(&api, |c| async move { c.create_operator_token(&req).await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                let scope = if t.admin {
                    "an admin token".to_string()
                } else {
                    format!("an operator token for {}", t.factories.join(", "))
                };
                eprintln!(
                    "{scope}, id {}: give it to the operator as {}; it is not shown again",
                    t.id, t.token_env
                );
                println!("{}", t.token);
            }
        }
        TokenCommand::List { api, json } => {
            let list = call(&api, |c| async move { c.list_operator_tokens().await }).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for t in &list.tokens {
                    print_token(t);
                }
            }
        }
        TokenCommand::Revoke { api, id } => {
            let id: types::RevokeOperatorTokenTokenId = id
                .parse()
                .map_err(|e| anyhow::anyhow!("`{id}` is not a token id: {e}"))?;
            let t = call(&api, |c| async move { c.revoke_operator_token(&id).await }).await?;
            eprintln!("revoked {}", t.id);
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

/// A `--repo` value as a `RepositoryTarget`: a URL, `host/owner/name` (the first part has a
/// dot), or `owner/name` for a repository the factory lists.
fn repo_target(r: &str) -> anyhow::Result<serde_json::Value> {
    let r = r.trim();
    if r.contains("://") || r.starts_with("git@") {
        return Ok(serde_json::json!({ "url": r }));
    }
    let parts: Vec<&str> = r.split('/').collect();
    match parts.as_slice() {
        [owner, name] => Ok(serde_json::json!({ "owner": owner, "name": name })),
        [host, .., name] if host.contains('.') && parts.len() >= 3 => Ok(serde_json::json!({
            "host": host,
            "owner": parts[1..parts.len() - 1].join("/"),
            "name": name,
        })),
        _ => anyhow::bail!("--repo takes owner/name, host/owner/name or a URL, not `{r}`"),
    }
}

async fn code_host_command(cmd: CodeHostCommand) -> anyhow::Result<ExitCode> {
    match cmd {
        CodeHostCommand::List { api, json } => {
            let list = call(&api, |c| async move { c.list_code_hosts().await }).await?;
            let v = serde_json::to_value(&list)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                for h in v["hosts"].as_array().into_iter().flatten() {
                    let s = |k: &str| h[k].as_str().unwrap_or("").to_string();
                    let fork = h["forkNamespace"]
                        .as_str()
                        .map(|f| format!(", forks to {f}"))
                        .unwrap_or_default();
                    println!(
                        "{:<24} {:<9} {:<9} {}{}",
                        s("host"),
                        s("kind"),
                        s("authMethod"),
                        s("source"),
                        fork
                    );
                }
            }
        }
        CodeHostCommand::Put {
            api,
            host,
            kind,
            api_url,
            clone_url,
            app_id,
            app_key_secret,
            token_secret,
            pull_request_user_secret,
            fork_namespace,
            json,
        } => {
            let mut auth = serde_json::json!({});
            if let (Some(id), Some(k)) = (app_id, app_key_secret) {
                auth["githubApp"] = serde_json::json!({ "appId": id, "privateKeySecretName": k });
            }
            if let Some(t) = token_secret {
                auth["token"] = serde_json::json!({ "secretName": t });
            }
            if let Some(t) = pull_request_user_secret {
                auth["pullRequestUser"] = serde_json::json!({ "secretName": t });
            }
            let mut req = serde_json::json!({ "kind": kind, "auth": auth });
            if let Some(u) = api_url {
                req["apiUrl"] = serde_json::json!(u);
            }
            if let Some(u) = clone_url {
                req["cloneUrl"] = serde_json::json!(u);
            }
            if let Some(f) = fork_namespace {
                req["forkNamespace"] = serde_json::json!(f);
            }
            let req: types::CodeHostRequest = serde_json::from_value(req).context("build the request")?;
            let h = call(&api, |c| async move { c.put_code_host(&host, &req).await }).await?;
            let v = serde_json::to_value(&h)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                println!(
                    "{} ({}, {})",
                    v["host"].as_str().unwrap_or(""),
                    v["kind"].as_str().unwrap_or(""),
                    v["authMethod"].as_str().unwrap_or("")
                );
                let ok = v["check"]["ok"].as_bool().unwrap_or(false);
                println!("  credential check: {}", if ok { "ok" } else { "FAILED" });
                for n in v["check"]["notes"].as_array().into_iter().flatten() {
                    println!("  {}", n.as_str().unwrap_or(""));
                }
            }
        }
        CodeHostCommand::Delete { api, host } => {
            call(&api, |c| async move { c.delete_code_host(&host).await }).await?;
            println!("removed");
        }
    }
    Ok(ExitCode::SUCCESS)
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
    for c in r["contributions"].as_array().into_iter().flatten() {
        let repo = &c["repository"];
        println!(
            "  contribution {}/{}/{}: {} on {} ({}){}",
            repo["host"].as_str().unwrap_or(""),
            repo["owner"].as_str().unwrap_or(""),
            repo["name"].as_str().unwrap_or(""),
            c["state"].as_str().unwrap_or(""),
            c["branch"].as_str().unwrap_or(""),
            c["mode"].as_str().unwrap_or(""),
            c["pullRequest"]["url"]
                .as_str()
                .map(|u| format!(" {u}"))
                .unwrap_or_default()
        );
        if let Some(d) = c["detail"].as_str() {
            println!("    {d}");
        }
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
            let v = serde_json::from_slice::<serde_json::Value>(&body).ok();
            let mut detail = v
                .as_ref()
                .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(str::to_string))
                .unwrap_or_default();
            // A 422 names what to fix in its diagnostics.
            for d in v
                .as_ref()
                .and_then(|v| v.get("diagnostics"))
                .and_then(|d| d.as_array())
                .into_iter()
                .flatten()
            {
                detail.push_str(&format!(
                    "\n  {}: {}",
                    d["rule"].as_str().unwrap_or("error"),
                    d["message"].as_str().unwrap_or("")
                ));
            }
            let hint = match status.as_u16() {
                401 if api.token.is_none() => "; set FORGE_TOKEN to the operator token `forge serve` printed",
                401 if api.token.as_deref().is_some_and(|t| t.starts_with("forge_rn_")) => {
                    "; FORGE_TOKEN holds the runner token, which is only for `forge agent`"
                }
                401 => "; FORGE_TOKEN is not an active operator token",
                403 if api.token.as_deref().is_some_and(|t| !t.starts_with("forge_rn_")) => {
                    "; this needs the admin token"
                }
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
    let built = if v.built_phases.is_empty() {
        String::new()
    } else {
        format!(
            " (built: {})",
            v.built_phases
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    println!(
        "server phase {}{built}; {} error(s), {} warning(s), {} note(s)",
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
