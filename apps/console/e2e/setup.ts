// Starts `forge serve` (with the console from apps/console/out) on a copy of
// examples/spec-driven that runs on the host runner, a `forge agent`, and one run.
import { spawn, execFileSync } from "node:child_process";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { repoRoot, stateFile, type E2EState } from "./env";

/** The agent: slow output on intake (15 lines, one a second) so the browser can follow the log, then the example's stages,
 * the judge of the implement scorer that setup adds, and benchmark trials: the implementer alone,
 * which checks that it starts from the task's pinned commit, then Forge's correctness judge. */
const SCRIPT = `#!/bin/sh
set -eu
cat > /dev/null
r=.forge/result.json
case "$FORGE_SESSION_KIND:$FORGE_STAGE" in
  stage:intake)
    for i in $(seq 1 15); do echo "intake line $i"; sleep 1; done
    echo '{"outputs":"Add --dry-run.","next":"spec"}' > $r ;;
  stage:spec) echo "writing the spec"; echo '{"outputs":"SPEC: --dry-run writes nothing."}' > $r ;;
  routing:spec) echo '{"next":"plan"}' > $r ;;
  stage:plan) echo "planning"; echo '{"outputs":"1. Add the flag."}' > $r ;;
  stage:implement) echo "implementing"; echo '{"outputs":"the diff"}' > $r ;;
  stage:audit) echo '{"outputs":"PASS"}' > $r ;;
  routing:audit) echo '{"next":"handoff"}' > $r ;;
  stage:handoff) echo '{"outputs":"Opened it.","pullRequest":"https://example.test/acme/widgets/pull/1"}' > $r ;;
  scorer:implement) echo "judging"; echo '{"label":"approve"}' > $r ;;
  stage:implementer) test "$(git -C repos/acme/widgets rev-parse HEAD)" = "$(cat "$(dirname "$0")/start-commit")"; echo '{"outputs":"the diff"}' > $r ;;
  scorer:) echo "judging the trial"; echo '{"label":"pass"}' > $r ;;
  *) echo "unexpected $FORGE_SESSION_KIND:$FORGE_STAGE" >&2; exit 5 ;;
esac
`;

const SCORER = `---
name: implement-review
description: Grades the implement stage's change against the plan.
stages: [implement]
labels:
  - value: approve
    score: 1
    description: The change does what the plan says.
  - value: revise
    score: 0
    description: The change misses part of the plan.
passingScore: 0.5
---
Read the plan and the change. Choose approve when the change does what the plan says, and revise otherwise.
`;

function git(cwd: string, ...args: string[]) {
  execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.test", "-c", "init.defaultBranch=main", ...args], {
    cwd,
    stdio: "pipe",
  });
}

export default async function setup() {
  const port = Number(process.env.FORGE_E2E_PORT ?? 18741);
  const forge = process.env.FORGE_BIN ?? join(repoRoot, "target/debug/forge");
  const consoleDir = process.env.FORGE_CONSOLE_DIR ?? join(repoRoot, "apps/console/out");
  const root = mkdtempSync(join(tmpdir(), "forge-console-e2e-"));

  // acme/widgets as a bare repository with one commit.
  const src = join(root, "src");
  mkdirSync(src);
  git(src, "init", "-q");
  writeFileSync(join(src, "README.md"), "widgets\n");
  git(src, "add", ".");
  git(src, "commit", "-q", "-m", "first widget");
  mkdirSync(join(root, "srv/acme"), { recursive: true });
  git(root, "clone", "-q", "--bare", src, join(root, "srv/acme/widgets.git"));
  // A second commit on the default branch, so a trial that ignores its pinned first commit fails.
  const first = execFileSync("git", ["rev-parse", "HEAD"], { cwd: src, encoding: "utf8" }).trim();
  writeFileSync(join(src, "README.md"), "widgets, two\n");
  git(src, "commit", "-q", "-am", "second widget");
  git(src, "push", "-q", join(root, "srv/acme/widgets.git"), "HEAD:main");
  writeFileSync(join(root, "start-commit"), `${first}\n`);

  // The example on the host runner, in its own git work tree so the console shows git status.
  const factory = join(root, "factory");
  cpSync(join(repoRoot, "examples/spec-driven"), factory, { recursive: true });
  const f = join(factory, "factory.yaml");
  writeFileSync(f, readFileSync(f, "utf8").replace("\n  runner: linux\n", "\n") + "scorerDefaults:\n  model: judge-model\n");
  // The benchmark suite on the host runner, its task pinned to the first widgets commit.
  const suite = join(factory, "benchmarks/implementation-bench/suite.yaml");
  writeFileSync(suite, readFileSync(suite, "utf8").replace("\n  runner: linux\n", "\n"));
  const task = join(factory, "benchmarks/implementation-bench/tasks/dry-run-flag.yaml");
  writeFileSync(task, readFileSync(task, "utf8").replace(/@[0-9a-f]{40}/, `@${first}`));
  // A scorer on the implement stage, so the run detail shows a score.
  mkdirSync(join(factory, "scorers/implement-review"), { recursive: true });
  writeFileSync(join(factory, "scorers/implement-review/scorer.md"), SCORER);
  git(factory, "init", "-q");
  git(factory, "add", "-A");
  git(factory, "commit", "-q", "-m", "factory");

  const script = join(root, "fake-agent.sh");
  writeFileSync(script, SCRIPT);
  chmodSync(script, 0o755);

  const api = `http://127.0.0.1:${port}`;
  const serve = spawn(forge, ["serve"], {
    env: {
      ...process.env,
      FORGE_LISTEN: `127.0.0.1:${port}`,
      FORGE_FACTORY: factory,
      FORGE_DB: join(root, "forge.sqlite"),
      FORGE_CONSOLE_DIR: consoleDir,
      FORGE_LOCAL_RUNNERS: "off",
      FORGE_EXECUTORS: JSON.stringify({ "claude-code": ["/bin/sh", script], default: ["/bin/sh", script] }),
      GITHUB_TOKEN: "ghp_e2e",
      ANTHROPIC_API_KEY: "sk-e2e",
      SENTRY_WEBHOOK_SECRET: "sentry-e2e",
      FORGE_API: "",
    },
    stdio: ["ignore", "inherit", "pipe"],
  });
  let token = "";
  let runner = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("forge serve did not start")), 20_000);
    const lines = createInterface({ input: serve.stderr! });
    lines.on("line", (line) => {
      if (line.startsWith("forge_op_")) token = line.trim();
      else if (line.startsWith("forge_rn_")) runner = line.trim();
      else process.stderr.write(`[serve] ${line}\n`);
      if (line.includes("listening on")) {
        clearTimeout(timer);
        resolve();
      }
    });
    serve.on("exit", (code) => reject(new Error(`forge serve exited with ${code}`)));
  });
  for (let i = 0; ; i++) {
    try {
      await fetch(`${api}/openapi.json`);
      break;
    } catch {
      if (i > 100) throw new Error("forge serve does not answer");
      await new Promise((r) => setTimeout(r, 100));
    }
  }

  const agent = spawn(forge, ["agent", "--machine", "e2e-machine", "--workdir", join(root, "agent"), "--poll-seconds", "1"], {
    env: {
      ...process.env,
      FORGE_API: api,
      FORGE_RUNNER_TOKEN: runner,
      FORGE_RUNNER_ALLOWED_EXECUTABLES: "/bin/sh",
      FORGE_AGENT_REPO_URL: `file://${root}/srv/{owner}/{name}.git`,
    },
    stdio: ["ignore", "inherit", "inherit"],
  });

  const state: E2EState = {
    api,
    token,
    runner,
    factory,
    pids: [agent.pid!, serve.pid!],
    root,
  };
  mkdirSync(dirname(stateFile), { recursive: true });
  writeFileSync(stateFile, JSON.stringify(state, null, 2));
  serve.unref();
  agent.unref();
}
