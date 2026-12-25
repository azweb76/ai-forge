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

## Try the local starter

Install Claude Code, put `claude` on your `PATH`, and sign in to Claude Code on the host. From the AI Forge checkout, run `make run`. With a fresh database, Forge creates **Local starter** under `factories/default` beside the database and starts its built-in host runner. Open the [local console](http://127.0.0.1:8740/console/) and sign in with the admin token printed on first start. Start a run with “Plan a small command-line tool that counts words in a text file.” The completed `plan` stage shows the checklist.

The starter runs one `claude-code` stage on your machine with your Claude Code login. It needs no Docker, repository checkout, GitHub setup, or runner token. The host runner grants Claude Code print mode permission to write the result file. See [the executor settings](runners-and-executors.md#executors) for how this works. To use a replacement executor, configure `FORGE_EXECUTORS` before starting. Host sessions run with the permissions of the Forge account. Use factory files and run inputs you trust.

When the selected database already holds your factories, `make run` serves those factories. An explicit `FORGE_FACTORY` selects the tree for `default`. You can add the starter to a running local server using its admin token in `FORGE_TOKEN`. From the checkout, run `forge factory add local examples/local` with an unused factory ID, using `./target/release/forge` if `forge` is outside your `PATH`. Select that factory in the console. The built-in host runner registers again about every 15 seconds while idle.

The starter uses the built-in `host` endpoint because the worker leaves `runner` unset. A worker with `runner: linux` queues work on the `linux` endpoint. The built-in Docker runner can serve that endpoint on a Linux host when Forge finds a Linux runner file and Docker is available at startup.

## On your own machine

```sh
cd path/to/your/factory        # a directory with factory.yaml
/path/to/ai-forge/target/release/forge serve
```

With no other settings, `forge serve` serves the directory as the factory `default`, seeds the built-in `claude-code` executor, and starts a host runner. On a Linux host, it also starts a Docker runner if it finds a Linux runner file and Docker is available at startup. Sign in to Claude Code for local Claude sessions. Run `gh auth login` if your factory needs `GITHUB_TOKEN` from `gh auth token`.

The first start creates `forge.sqlite` and prints an **admin token**, once. Open <http://127.0.0.1:8740/console/> and sign in with it. The console keeps the token in the page's memory only, so a reload asks again. For the CLI:

```sh
export FORGE_TOKEN=forge_op_...
forge validate
forge run start "Add a --verbose flag"
```

Lost the token? Restart with `forge serve --rotate-admin-token` for a new one.

## On a server

Set `FORGE_LISTEN` to the server's address, `FORGE_API` to its HTTPS URL, and `FORGE_TLS_CERT` and `FORGE_TLS_KEY` to the certificate and key paths. Set `FORGE_LOCAL_RUNNERS=on` to run sessions in the Forge process on a non-loopback address.

### Reach it from other machines

- A runner or the CLI that trusts your own CA takes `FORGE_CA_CERT=forge-ca.pem`.
- Webhook senders that reach the server under another host name, through a tunnel or an ingress, need that name in `FORGE_INGRESS_HOSTS` (`host[:port]`, comma-separated). Only the two intake routes answer it.
- A proxy in front of `forge serve` must pass the `FORGE_API` host.

## Add factories

One forge hosts many factories. Each is a directory on the server's disk, with its own runs, runner endpoints, executors and tokens; secrets come from the one server environment.

```sh
forge factory add payments /srv/factories/payments   # no restart
forge factory list --status                          # with health, as the Fleet page shows it
forge factory remove payments                        # refused while a run is unfinished; history stays
```

Adding a factory trusts its files with every variable in the server's environment, because a factory's files can name any of them. Give each factory's credentials their own names, such as `PAYMENTS_GITHUB_TOKEN`, to keep them apart.

In the console, enter a factory ID to create `factories/<id>` beside the database. Setup writes the predefined Local starter files there. Import an existing directory if you already have factory files. Console edits are saved in place, and you can commit them yourself.

## Tokens

| Token | Made by | Reaches |
| --- | --- | --- |
| Admin | First start, `forge token create --admin`, `--rotate-admin-token` | Every factory and the admin operations: factories, tokens, code hosts, links. |
| Operator | `forge token create --factory payments` (repeatable), or **Access** | The factories it names. Any other factory answers 404. |
The server stores only hashes of admin and operator tokens. Forge’s built-in runners use a separate credential created for the current server process.

## Connect runners

Forge starts the host runner automatically on loopback. A Linux host with Docker available at startup can also serve Linux runner files. See [Runners, executors and sandboxes](runners-and-executors.md).

## Set up executors and code hosts

Choose a harness and model in the factory files. Forge supplies the executor and accepts deployment-wide executor commands through `FORGE_EXECUTORS`. Set up [a code host](repositories.md#register-a-code-host) separately if Forge needs repository credentials.

## Keep the data safe

| File | Holds | Care |
| --- | --- | --- |
| `forge.sqlite` (`FORGE_DB`) | Runs, logs (redacted), tokens (hashed), executors, deliveries, scores, audit log | Back it up with SQLite's `.backup`, or stop the server and copy it. |
| `forge.sqlite.oidc-key` (`FORGE_OIDC_KEY`) | The key that signs every factory's cloud identity tokens | Mode 0600. Anyone who reads it can mint tokens for any factory. |
| Factory directories | The factories | Keep them in git. |

On the first start after upgrading, Forge archives legacy factory settings in SQLite and switches registered factories to automatic runners and Forge-wide executors. Existing factory definitions and run history stay in place.

## Watch other forges

One console can show the factories of several forges. On the home forge, an admin adds each other forge on **Access → Linked forges**; on each linked forge, its admin allows the home console with `FORGE_CONSOLE_ORIGINS=https://forge.example.com`. See [Watch several forges](operate-the-fleet.md#watch-several-forges). `FORGE_NAME` sets the name a forge shows.

Every setting is in [CLI, API and settings](reference.md#server-settings).
