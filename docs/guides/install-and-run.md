---
title: Install and run a forge
summary: Build Forge, start it on your machine or a server, sign in, add factories, issue tokens, put it behind TLS, connect runners on other machines, and keep its data safe.
order: 30
group: Run Forge
---

# Install and run a forge

A forge is one `forge serve` process and its database. It serves the API, the console and the intake routes, and on your own machine it also runs the runners.

## Build it

You need Rust 1.88 or newer, Node 22 and pnpm 12, and Docker if sessions run in containers.

```sh
git clone https://github.com/azweb76/ai-forge && cd ai-forge
make            # builds the console and the forge and forge-runner binaries, console embedded
```

The binaries are in `target/release/`. `forge` is the server, the CLI and a runner; `forge-runner` is the runner alone, for machines that only run sessions.

## On your own machine

```sh
cd path/to/your/factory        # a directory with factory.yaml
/path/to/ai-forge/target/release/forge serve
```

That one command is enough. With no other settings it serves the directory as the factory `default`, sets the `claude-code` executor to `claude -p --model {model}`, runs a host runner (and a docker runner for Linux runner files when Docker is running), and takes your own logins: `GITHUB_TOKEN` from `gh auth token`, and your Claude Code login for `claude` on the host runner. Run `gh auth login` and `claude` once first.

The first start creates `forge.sqlite` and prints an **admin token**, once. Open <http://127.0.0.1:8740/console/> and sign in with it. The console keeps the token in the page's memory only, so a reload asks again. For the CLI:

```sh
export FORGE_TOKEN=forge_op_...
forge validate
forge run start "Add a --verbose flag"
```

Lost the token? Restart with `forge serve --rotate-admin-token` for a new one.

## On a server

```mermaid
flowchart LR
  you["People<br/>console and CLI"] -- "HTTPS" --> serve
  senders["Webhook senders"] -- "HTTPS, through an<br/>ingress or tunnel" --> serve
  subgraph server["Server"]
    serve["forge serve<br/>FORGE_LISTEN=10.0.0.5:8740<br/>TLS"]
    db[("forge.sqlite<br/>+ OIDC key")]
    trees["Factory directories<br/>(git clones)"]
    serve --- db
    serve --- trees
  end
  subgraph pool["Runner machines"]
    r1["forge agent --provider docker<br/>--name linux"]
    r2["forge agent --provider host<br/>--os macos"]
  end
  r1 -- "HTTPS, runner token" --> serve
  r2 -- "HTTPS, runner token" --> serve
  serve -- "pushes, pull requests" --> code["Code hosts"]
```

```sh
export FORGE_LISTEN=10.0.0.5:8740
export FORGE_API=https://forge.example.com:8740
export FORGE_TLS_CERT=/etc/forge/cert.pem FORGE_TLS_KEY=/etc/forge/key.pem
export FORGE_DB=/var/lib/forge/forge.sqlite
export FORGE_LOCAL_RUNNERS=off                 # run runners on their own machines
export ANTHROPIC_API_KEY=... GITHUB_TOKEN=...  # every secret the factories name
forge serve
```

- A non-loopback `FORGE_LISTEN` needs TLS and `FORGE_API`; the server refuses to start without them.
- The server answers only the `Host` in `FORGE_API` (plus loopback names when it is unset), which blocks DNS rebinding.
- Only one `forge serve` can hold a database. Runners scale out; the server does not.
- Secrets are environment variables of `forge serve`. Set them there and restart. A factory's **Settings → Secrets** shows which are missing.

### Reach it from other machines

- A runner or the CLI that trusts your own CA takes `FORGE_CA_CERT=forge-ca.pem`.
- Webhook senders that reach the server under another host name, through a tunnel or an ingress, need that name in `FORGE_INGRESS_HOSTS` (`host[:port]`, comma-separated). Only the two intake routes answer it.
- A proxy in front of `forge serve` must pass the `FORGE_API` host.

## Add factories

One forge hosts many factories. Each is a directory on the server's disk, with its own runs, runner endpoints, executors and tokens; secrets come from the one server environment.

```sh
forge factory add payments /srv/factories/payments   # no restart
forge factory list --status                          # with health, as the Fleet page shows it
forge factory disable payments                       # no new runs; runs in progress finish
forge factory remove payments                        # refused while a run is unfinished; history stays
```

Adding a factory trusts its files with every variable in the server's environment, because a factory's files can name any of them. Give each factory's credentials their own names, such as `PAYMENTS_GITHUB_TOKEN`, to keep them apart.

Keep each factory directory a git clone. The console edits it in place, and can publish those edits as a pull request to the factory's own repository; see [Publish factory edits as a pull request](operate-the-fleet.md#publish-factory-edits-as-a-pull-request).

## Tokens

| Token | Made by | Reaches |
| --- | --- | --- |
| Admin | First start, `forge token create --admin`, `--rotate-admin-token` | Every factory and the admin operations: factories, tokens, code hosts, links. |
| Operator | `forge token create --factory payments` (repeatable), or **Access** | The factories it names. Any other factory answers 404. |
| Runner | `forge runner token linux --factory payments`, `--shared` for several | `claim`, `heartbeat`, `log` and `result` for its endpoints only. |

Every token is printed once, and the server stores only a hash. `forge token list` and `forge token revoke ID` manage admin and operator tokens. `forge runner tokens` and `forge runner revoke ID` manage shared runner tokens; an endpoint's own token is replaced each time you run `forge runner token` for it (`--keep-token` keeps it). The **Access** page does all of this for admins.

## Connect runners

On each runner machine:

```sh
export FORGE_API=https://forge.example.com:8740
export FORGE_RUNNER_TOKEN=forge_rn_...               # from forge runner token linux
export FORGE_RUNNER_ALLOWED_EXECUTABLES=claude       # the programs sessions may start
forge agent --provider docker --name linux --machine build-1
```

Start as many machines for one endpoint as you like; each claims one session at a time. A host runner clones with the machine's own git credentials unless a code host is registered. See [Runners, executors and sandboxes](runners-and-executors.md).

## Set up executors and code hosts

- **Executors**: the factory's **Executors** page, or `FORGE_EXECUTORS='{"claude-code": ["claude", "-p", "--model", "{model}"]}'` on the server.
- **Code hosts**, so Forge can clone private repositories, push and open pull requests with short-lived tokens: `forge code-host put`, or **Access → Code hosts**. See [Register a code host](repositories.md#register-a-code-host).

## Keep the data safe

| File | Holds | Care |
| --- | --- | --- |
| `forge.sqlite` (`FORGE_DB`) | Runs, logs (redacted), tokens (hashed), executors, deliveries, scores, audit log | Back it up with SQLite's `.backup`, or stop the server and copy it. |
| `forge.sqlite.oidc-key` (`FORGE_OIDC_KEY`) | The key that signs every factory's cloud identity tokens | Mode 0600. Anyone who reads it can mint tokens for any factory. |
| Factory directories | The factories | Keep them in git. |

Upgrading: build the new version and restart. The server migrates the database on start. Back it up first.

## Watch other forges

One console can show the factories of several forges. On the home forge, an admin adds each other forge on **Access → Linked forges**; on each linked forge, its admin allows the home console with `FORGE_CONSOLE_ORIGINS=https://forge.example.com`. See [Watch several forges](operate-the-fleet.md#watch-several-forges). `FORGE_NAME` sets the name a forge shows.

Every setting is in [CLI, API and settings](reference.md#server-settings).
