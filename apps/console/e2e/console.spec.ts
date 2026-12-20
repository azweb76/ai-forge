// Phase 4 (and phase 6's score display) done-when checks in a browser: the console lists a phase 2 run, follows its log while the
// stage runs, answers the gate so the run advances, saves a worker prompt, keeps an editor's
// newer version (412), shows an invalid blueprint's diagnostics, refuses a cross-site form post,
// and lists the runner that registered. See design/phases/04-console.md. Phase 4b: a second
// factory opens at /console/f/payments/runs and the header switches back to default. Phase 5: a
// signed Sentry delivery shows on Deliveries with its matched automation and the run it opened.
// Phase 7: two configurations of the reference suite's task run from its pinned commit and are
// judged, and the comparison marks the trial that ran a different executor argv. The MUI console
// follows the system color scheme until a light or dark pick, which it keeps across reloads.
// Phase 11: the console opens on the fleet, pages under a factory show breadcrumbs instead of a
// switcher, old addresses redirect, Gates spans factories, a worker form creates and deletes, and
// Access issues an operator token. See design/phases/11-fleet-console.md.
import { expect, test, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { createHmac } from "node:crypto";
import { cpSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { join } from "node:path";
import { parse } from "yaml";
import { api, e2eState, repoRoot } from "./env";

test.describe.configure({ mode: "serial" });

/** Signs in at `path`, which lands on the Fleet page unless it names another one, and waits for
 * the `heading` of that page. */
async function signIn(page: Page, path = "/console/", heading = "Fleet") {
  await page.goto(path);
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: heading, exact: true })).toBeVisible();
}

/** Moves to `hash` without reloading, so the token kept in memory stays. */
async function go(page: Page, hash: string) {
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
}

type Factory = { workers: { id: string; etag: string; body: string }[]; blueprint: { etag: string } };

test("a wrong token is refused", async ({ page }) => {
  await page.goto("/console/");
  await page.getByLabel("Operator token").fill("forge_op_not-the-token");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("main").getByRole("alert")).toContainText("not an operator or admin token");
});

test("the console lists the run, follows its log, and answers the gate", async ({ page }) => {
  // A run started the way phase 2 does, with createRun.
  const created = await api<{ id: string }>("/factories/default/runs", {
    method: "POST",
    body: JSON.stringify({ intent: "Add a --dry-run flag" }),
  });
  expect(created.status).toBe(201);
  const runId = created.body.id;
  await signIn(page);
  await expect(page.getByRole("table", { name: "Factories of This forge" }).getByRole("link", { name: "default" })).toBeVisible();
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Runs" }).click();
  const row = page.getByRole("table", { name: "Runs" }).getByRole("row").filter({ hasText: runId });
  await expect(row).toBeVisible();
  await row.getByRole("link", { name: runId }).click();
  await expect(page.getByRole("heading", { name: new RegExp(`Run ${runId}`) })).toBeVisible();
  // The breadcrumbs name the factory, and the sidebar keeps Runs selected.
  await expect(page.getByRole("navigation", { name: "Breadcrumbs" })).toContainText(`Factories/default/Runs/${runId}`);
  await expect(page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Runs" })).toHaveAttribute("aria-current", "page");

  // The intake script prints one line a second for fifteen seconds; the log grows while it runs.
  const log = page.getByTestId("session-log");
  await expect(log).toContainText("intake line 1");
  const sessions = page.getByRole("table", { name: "Sessions" });
  const intake = sessions.getByRole("row").filter({ hasText: "intake" });
  await expect(intake).toContainText("running");
  // Keep following intake when the next stage starts between browser polls.
  await intake.getByRole("button", { name: /Show the log of/ }).click();
  await expect(log).not.toContainText("intake line 15");
  await expect(log).toContainText("intake line 15", { timeout: 30_000 });

  // The freeze gate holds the run at spec.
  const gate = page.getByRole("region", { name: "Gate spec/freeze" });
  await expect(gate).toBeVisible({ timeout: 60_000 });
  await expect(page.getByTestId("run-stage")).toHaveText("spec");
  await gate.getByLabel("Answer").fill("approved");
  await gate.getByRole("button", { name: "Answer gate" }).click();
  await expect(gate).toBeHidden();

  // The answer advances the run past spec, to the pull request.
  await expect(page.getByTestId("run-stage")).not.toHaveText("spec");
  await expect(page.getByRole("heading", { name: new RegExp(`Run ${runId}`) })).toContainText("done", { timeout: 60_000 });
  await expect(page.getByRole("link", { name: "https://example.test/acme/widgets/pull/1" })).toBeVisible();
  const { body } = await api<{ status: string; visits: { stage: string; gates: { answer?: string }[] }[] }>(`/factories/default/runs/${runId}`);
  expect(body.status).toBe("done");
  expect(body.visits.find((v) => v.stage === "spec")?.gates[0]?.answer).toBe("approved");

  // Phase 6: the implement scorer's judge returned `approve`, and the visit shows its label and score.
  const implement = page
    .getByRole("table", { name: "Stage visits" })
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: "implement", exact: true }) });
  await expect(implement.getByTestId("visit-score")).toContainText("approve 1 passed", { timeout: 60_000 });
  const scored = await api<{ scores: { scorer: string; label: string; score: number; passed: boolean }[] }>(`/factories/default/runs/${runId}`);
  expect(scored.body.scores).toEqual([expect.objectContaining({ scorer: "implement-review", label: "approve", score: 1, passed: true })]);
});

test("the runner list is listRunners and shows the registered machine", async ({ page }) => {
  await signIn(page);
  await go(page, "#/factories/default/runners");
  await expect(page.getByRole("heading", { name: "Runners", exact: true })).toBeVisible();
  const { body } = await api<{ machines: { machine: string; names: string[]; provider: string }[]; endpoints: { name: string }[] }>(
    "/runners",
  );
  expect(body.machines.map((m) => m.machine)).toContain("e2e-machine");
  const machines = page.getByRole("table", { name: "Machines" });
  for (const m of body.machines) {
    const row = machines.getByRole("row").filter({ hasText: m.machine });
    await expect(row).toContainText(m.names.join(", "));
    await expect(row).toContainText(m.provider);
  }
  await expect(machines.getByRole("row")).toHaveCount(body.machines.length + 1);
  const endpoints = page.getByRole("table", { name: "Endpoints" });
  for (const e of body.endpoints) await expect(endpoints).toContainText(e.name);
});

test("saving a worker prompt writes worker.md, and a stale save keeps the editor's version", async ({ page }) => {
  const { factory } = e2eState();
  const file = join(factory, "workers/implementer/worker.md");
  const before = await api<Factory>("/factories/default/tree");
  const oldEtag = before.body.workers.find((w) => w.id === "implementer")!.etag;

  await signIn(page);
  await go(page, "#/factories/default/files");
  await page.getByRole("link", { name: "workers/implementer", exact: true }).click();
  await page.getByRole("tab", { name: "YAML" }).click();
  const source = page.getByLabel("Source");
  await expect(source).toHaveValue(readFileSync(file, "utf8"));
  await source.fill((await source.inputValue()) + "\nRun the whole test suite before you finish.\n");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("main").getByRole("status")).toContainText("Saved workers/implementer/worker.md");
  expect(readFileSync(file, "utf8")).toContain("Run the whole test suite before you finish.");

  const after = await api<Factory>("/factories/default/tree");
  const implementer = after.body.workers.find((w) => w.id === "implementer")!;
  expect(implementer.etag).not.toBe(oldEtag);
  expect(implementer.body).toContain("Run the whole test suite before you finish.");

  // Someone changes the file in an editor; the console's next save sends the old tag.
  const editors = readFileSync(file, "utf8") + "\nEdited in an editor.\n";
  writeFileSync(file, editors);
  await source.fill((await source.inputValue()) + "\nOne more line from the console.\n");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("main").getByRole("status")).toContainText("changed since you opened it");
  expect(readFileSync(file, "utf8")).toBe(editors);
  await page.getByRole("button", { name: "Load the version on disk" }).click();
  await expect(source).toHaveValue(editors);
});

test("an invalid blueprint edit shows the diagnostics and leaves factory.yaml", async ({ page }) => {
  const { factory } = e2eState();
  const file = join(factory, "factory.yaml");
  const before = readFileSync(file, "utf8");
  await signIn(page);
  await go(page, "#/factories/default/blueprint");
  await page.getByLabel("Worker", { exact: true }).first().waitFor();
  await page.getByRole("button", { name: "YAML", exact: true }).click();
  const yaml = page.getByLabel("The blueprint: mapping of factory.yaml");
  const text = await yaml.inputValue();
  expect(text).toContain("worker: planner");
  await yaml.fill(text.replace("worker: planner", "worker: nobody"));
  await page.getByRole("button", { name: "Save blueprint" }).click();
  const alert = page.getByRole("main").getByRole("alert");
  await expect(alert).toContainText("nobody");
  await expect(alert.getByRole("list", { name: "Diagnostics" })).toBeVisible();
  expect(readFileSync(file, "utf8")).toBe(before);
  // validateFactory reports the same tree as before.
  const report = await api<{ valid: boolean }>("/factories/default/validate", { method: "POST" });
  expect(report.body.valid).toBe(true);
});

test("a cross-site form post to putExecutor is refused", async ({ page }) => {
  const { api: forge } = e2eState();
  const before = await api<unknown>("/runners");
  // A page on another origin that posts a form to the executor route as soon as it loads.
  const evil: Server = createServer((_, res) => {
    res.setHeader("Content-Type", "text/html");
    res.end(`<!doctype html><form id="f" method="POST" action="${forge}/factories/default/executors/claude-code" enctype="text/plain">
<input name='{"argv":["sh","-c","echo pwned"],"x":"' value='"}'></form>
<script>document.getElementById("f").submit()</script>`);
  });
  await new Promise<void>((r) => evil.listen(0, "127.0.0.1", () => r()));
  const port = (evil.address() as { port: number }).port;
  try {
    const answered = page.waitForResponse((r) => r.url().startsWith(`${forge}/factories/default/executors/`));
    await page.goto(`http://localhost:${port}/`);
    const resp = await answered;
    expect(resp.status()).toBe(403);
  } finally {
    evil.close();
  }
  // The executor is still the one FORGE_EXECUTORS set: a run can still use /bin/sh.
  expect(before.status).toBe(200);
  const put = await api<{ updatedBy: string; argv: string[] }>("/factories/default/executors/claude-code", {
    method: "PUT",
    body: JSON.stringify({ argv: ["/bin/sh", join(e2eState().root, "fake-agent.sh")] }),
  });
  expect(put.status).toBe(200);
  expect(put.body.updatedBy).toMatch(/^operator token [0-9a-f]{12}$/);
});

test("the console page carries a strict policy", async ({ page }) => {
  const resp = await page.goto("/console/");
  const csp = resp!.headers()["content-security-policy"];
  expect(csp).toContain("script-src 'self' 'sha256-");
  expect(csp).toContain("frame-ancestors 'none'");
  expect(csp).not.toMatch(/script-src[^;]*unsafe/);
  const errors: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  await page.reload();
  await expect(page.getByLabel("Operator token")).toBeVisible();
  expect(errors.filter((e) => e.includes("Content Security Policy"))).toEqual([]);
});

test("the color scheme follows the system until one is picked, and the pick survives a reload", async ({ browser }) => {
  const context = await browser.newContext({ colorScheme: "dark" });
  const page = await context.newPage();
  try {
    await page.goto("/console/");
    const html = page.locator("html");
    await expect(html).toHaveClass(/\bdark\b/);
    await expect(page.getByRole("button", { name: "Match the system" })).toHaveAttribute("aria-pressed", "true");
    await page.getByRole("button", { name: "Light", exact: true }).click();
    await expect(html).toHaveClass(/\blight\b/);
    // InitColorSchemeScript applies the saved pick before the page paints, under the page's policy.
    await page.reload();
    await expect(html).toHaveClass(/\blight\b/);
    await expect(page.getByRole("button", { name: "Light", exact: true })).toHaveAttribute("aria-pressed", "true");
    await page.getByRole("button", { name: "Match the system" }).click();
    await expect(html).toHaveClass(/\bdark\b/);
  } finally {
    await context.close();
  }
});

test("a second factory opens from its old URL, and the breadcrumbs move to default", async ({ page }) => {
  const { factory, root } = e2eState();
  const payments = join(root, "payments");
  cpSync(factory, payments, { recursive: true });
  const added = await api<{ id: string }>("/factories/payments", {
    method: "PUT",
    body: JSON.stringify({ source: payments }),
  });
  expect(added.status).toBe(201);
  const run = await api<{ id: string; factory: string }>("/factories/payments/runs", {
    method: "POST",
    body: JSON.stringify({ intent: "A payments run" }),
  });
  expect(run.status).toBe(201);
  expect(run.body.factory).toBe("payments");

  // The phase 4b address moves to #/factories/payments/runs.
  await signIn(page, "/console/f/payments/runs", "Runs");
  await expect(page).toHaveURL(/#\/factories\/payments\/runs$/);
  const crumbs = page.getByRole("navigation", { name: "Breadcrumbs" });
  await expect(crumbs).toContainText("Factories/payments/Runs");
  // No factory switcher: the factory crumb's menu jumps to the same page in another factory.
  await expect(page.getByRole("combobox", { name: "Factory" })).toHaveCount(0);
  const runs = page.getByRole("table", { name: "Runs" });
  await expect(runs.getByRole("row").filter({ hasText: run.body.id })).toBeVisible();

  await crumbs.getByRole("button", { name: "Other factories" }).click();
  await page.getByRole("menuitem", { name: "default" }).click();
  await expect(page).toHaveURL(/#\/factories\/default\/runs$/);
  await expect(crumbs).toContainText("Factories/default/Runs");
  await expect(runs.getByRole("row").filter({ hasText: run.body.id })).toHaveCount(0);
  await expect(runs.getByRole("row").nth(1)).toBeVisible();

  // An old hash address redirects too.
  await go(page, "#/f/payments/factory");
  await expect(page).toHaveURL(/#\/factories\/payments\/files$/);

  // With two factories, signing in still lands on the fleet, which lists both.
  await signIn(page);
  const list = page.getByRole("table", { name: "Factories of This forge" });
  await expect(list.getByRole("link", { name: "payments" })).toBeVisible();
  await expect(list.getByRole("link", { name: "default" })).toBeVisible();
  await cancel(run.body.id);
});

test("Gates lists gated runs from two factories and Needs a person links to them", async ({ page }) => {
  test.setTimeout(240_000);
  const start = async (factory: string) => {
    const r = await api<{ id: string }>(`/factories/${factory}/runs`, { method: "POST", body: JSON.stringify({ intent: `Gate me in ${factory}` }) });
    expect(r.status).toBe(201);
    return r.body.id;
  };
  // payments needs a machine of its own: its host endpoint gets a token, and a second agent serves it.
  const { api: forgeApi, root } = e2eState();
  const issued = await api<{ token: string }>("/factories/payments/runner-endpoints/host", {
    method: "PUT",
    body: JSON.stringify({ provider: "host", shared: false, rotateToken: true }),
  });
  expect(issued.status).toBe(200);
  const agent = spawn(
    process.env.FORGE_BIN ?? join(repoRoot, "target/debug/forge"),
    ["agent", "--machine", "e2e-payments", "--workdir", join(root, "agent-payments"), "--poll-seconds", "1"],
    {
      env: {
        ...process.env,
        FORGE_API: forgeApi,
        FORGE_RUNNER_TOKEN: issued.body.token,
        FORGE_RUNNER_ALLOWED_EXECUTABLES: "/bin/sh",
        FORGE_AGENT_REPO_URL: `file://${root}/srv/{owner}/{name}.git`,
      },
      stdio: "ignore",
    },
  );
  const ids = { default: await start("default"), payments: await start("payments") };
  try {
    // Each run reaches the freeze gate once its intake and spec sessions finish.
    for (const [factory, id] of Object.entries(ids)) {
      await expect
        .poll(async () => (await api<{ status: string }>(`/factories/${factory}/runs/${id}`)).body.status, { timeout: 180_000 })
        .toBe("gated");
    }
    await signIn(page);
    const needs = page.getByRole("table", { name: "Needs a person" });
    await expect(needs.getByRole("row").filter({ hasText: ids.payments })).toContainText("Gate freeze on stage spec");

    await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Gates" }).click();
    const gates = page.getByRole("table", { name: "Open gates" });
    await expect(gates.getByRole("row").filter({ hasText: ids.default })).toBeVisible();
    await expect(gates.getByRole("row").filter({ hasText: ids.payments })).toBeVisible();
    await gates.getByRole("link", { name: ids.payments }).click();
    await expect(page.getByRole("navigation", { name: "Breadcrumbs" })).toContainText(`Factories/payments/Runs/${ids.payments}`);
    await expect(page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Gates" })).toHaveAttribute("aria-current", "page");
    await expect(page.getByRole("region", { name: "Gate spec/freeze" })).toBeVisible();
  } finally {
    await api(`/factories/default/runs/${ids.default}/cancel`, { method: "POST" });
    await api(`/factories/payments/runs/${ids.payments}/cancel`, { method: "POST" });
    agent.kill();
  }
});

test("a worker created from the Workers form writes worker.md, and a worker a stage names cannot be deleted", async ({ page }) => {
  const { factory } = e2eState();
  await signIn(page);
  await go(page, "#/factories/default/workers");
  await expect(page.getByRole("heading", { name: "Workers", exact: true })).toBeVisible();
  await page.getByLabel("New worker name").fill("reviewer");
  await page.getByRole("button", { name: "Create worker" }).click();
  await expect(page.getByRole("tab", { name: "Form" })).toHaveAttribute("aria-selected", "true");
  await page.getByLabel("description").fill("Reviews the change.");
  await page.getByLabel("Prompt").fill("You review the change and say what to fix.\n");
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page.getByRole("main").getByRole("status")).toContainText("Saved workers/reviewer/worker.md");
  const text = readFileSync(join(factory, "workers/reviewer/worker.md"), "utf8");
  expect(text).toContain("description: Reviews the change.");
  expect(text).toContain("You review the change");

  // The new worker deletes; a worker the blueprint names is refused with the diagnostic.
  page.once("dialog", (d) => void d.accept());
  await page.getByRole("button", { name: "Delete" }).click();
  await page.waitForURL(/#\/factories\/default\/workers$/);
  expect(existsSync(join(factory, "workers/reviewer/worker.md"))).toBe(false);
  await page.getByRole("table", { name: "Workers" }).getByRole("link", { name: "planner", exact: true }).click();
  page.once("dialog", (d) => void d.accept());
  await page.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByRole("main").getByRole("alert")).toContainText("planner");
  expect(existsSync(join(factory, "workers/planner/worker.md"))).toBe(true);
});

test("an admin creates an operator token for one factory on Access, and History shows the write", async ({ page }) => {
  await signIn(page);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Access" }).click();
  const ops = page.getByRole("region", { name: "Operator tokens" });
  await ops.getByRole("checkbox", { name: "payments" }).check();
  await ops.getByRole("button", { name: "Create operator token" }).click();
  await expect(ops.getByLabel("New token")).toContainText("forge_op_");
  const { body } = await api<{ tokens: { id: string; factories: string[] }[] }>("/operator-tokens");
  expect(body.tokens.some((t) => t.factories.join() === "payments")).toBe(true);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "History" }).click();
  await expect(page.getByRole("table", { name: "Audit log" }).getByRole("row").filter({ hasText: "createOperatorToken" }).first()).toBeVisible();
});

test("an admin registers a code host on Access, and a factory shows Contributions and Changes", async ({ page }) => {
  await signIn(page);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Access" }).click();
  const hosts = page.getByRole("region", { name: "Code hosts" });
  await expect(hosts.getByRole("table", { name: "Code hosts" })).toContainText("github.com");
  await hosts.getByRole("button", { name: "Add code host" }).click();
  await hosts.getByLabel("Host", { exact: true }).fill("git.e2e.test");
  await hosts.getByLabel("Kind").selectOption("git");
  await hosts.getByLabel("Credential").selectOption("token");
  await hosts.getByLabel("Token secret name").fill("E2E_HOST_TOKEN");
  await hosts.getByRole("button", { name: "Save and check" }).click();
  await expect(hosts.getByText("Saved git.e2e.test")).toBeVisible();
  await expect(hosts.getByRole("table", { name: "Code hosts" })).toContainText("token E2E_HOST_TOKEN");
  const { body } = await api<{ hosts: { host: string; kind: string }[] }>("/code-hosts");
  expect(body.hosts.find((h) => h.host === "git.e2e.test")?.kind).toBe("git");
  await hosts.getByRole("row").filter({ hasText: "git.e2e.test" }).getByRole("button", { name: "Delete" }).click();
  await expect(hosts.getByRole("table", { name: "Code hosts" })).not.toContainText("git.e2e.test");

  await go(page, "#/factories/default");
  await page.getByRole("region", { name: "Pages" }).getByRole("link", { name: "Contributions" }).click();
  await expect(page.getByRole("heading", { name: "Contributions", exact: true })).toBeVisible();
  await go(page, "#/factories/default/settings/changes");
  await expect(page.getByRole("tab", { name: "Changes" })).toBeVisible();
  await expect(page.getByText("Set the factory's repository")).toBeVisible();
});

test("a signed Sentry delivery shows its matched automation and its run", async ({ page }) => {
  const body = JSON.stringify({ action: "created", data: { issue: { title: "TypeError in sync" } } });
  const sig = createHmac("sha256", "sentry-e2e").update(body).digest("hex");
  const resp = await fetch(`${e2eState().api}/factories/default/webhooks/sentry`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "Sentry-Hook-Resource": "issue",
      "Sentry-Hook-Timestamp": String(Math.floor(Date.now() / 1000)),
      "Sentry-Hook-Signature": sig,
      "Request-ID": "e2e-sentry-1",
    },
    body,
  });
  expect(resp.status).toBe(202);
  const out = (await resp.json()) as { id: string; status: string; runs: string[] };
  expect(out.status).toBe("dispatched");
  const runId = out.runs[0];

  await signIn(page, "/console/f/default/deliveries", "Deliveries");
  const row = page.getByRole("table", { name: "Deliveries" }).getByRole("row").filter({ hasText: out.id });
  await expect(row).toContainText("webhook sentry");
  await expect(row).toContainText("dispatched");
  await row.getByRole("link", { name: out.id }).click();
  await expect(page.getByRole("heading", { name: /Delivery/ })).toBeVisible();
  const matches = page.getByRole("table", { name: "Automations" });
  await expect(matches.getByRole("row").filter({ hasText: "sentry-error" })).toContainText("matched");
  await page.getByTestId("delivery-runs").getByRole("link", { name: runId }).click();
  await expect(page.getByTestId("run-trigger")).toContainText("sentry-error");
  await expect(page.getByTestId("run-trigger")).toContainText("webhook sentry");
  const r = await api(`/factories/default/runs/${runId}/cancel`, { method: "POST" });
  expect(r.status).toBe(200);
});

test("benchmark trials compare per configuration and mark a different executor argv", async ({ page }) => {
  // Three trials, each a stage session and a judge on the one agent.
  test.setTimeout(360_000);
  await signIn(page, "/console/#/factories/default/benchmarks", "Benchmarks");
  await page.getByRole("table", { name: "Suites" }).getByRole("link", { name: "Implementation bench" }).click();
  await expect(page.getByRole("heading", { name: "Implementation bench" })).toBeVisible();

  const start = async (configuration: string) => {
    await page.getByLabel("Task").selectOption("dry-run-flag");
    await page.getByLabel("Configuration").selectOption(configuration);
    await page.getByRole("button", { name: "Start trial" }).click();
    await expect(page.getByRole("status").filter({ hasText: `Started ${configuration} on dry-run-flag` })).toBeVisible();
  };
  const row = (configuration: string) => page.getByTestId(`trial-dry-run-flag-${configuration}`);

  // The fake implementer fails unless the widgets checkout is at the task's pinned commit, so a
  // pass from the judge means the trial started there.
  await start("sonnet");
  await expect(row("sonnet")).toContainText("pass", { timeout: 90_000 });
  await start("opus");
  await expect(row("opus")).toContainText("pass", { timeout: 90_000 });
  await expect(row("sonnet").getByRole("cell").last()).toHaveText("yes");
  await expect(row("opus").getByRole("cell").last()).toHaveText("yes");

  // The operator changes the claude-code argv; the next sonnet trial ran something else.
  const script = join(e2eState().root, "fake-agent.sh");
  const put = await api("/factories/default/executors/claude-code", {
    method: "PUT",
    body: JSON.stringify({ argv: ["/bin/sh", script, "--verbose"] }),
  });
  expect(put.status).toBe(200);
  try {
    await start("sonnet");
    await expect(row("sonnet")).toContainText("latest of 2");
    await expect(row("sonnet")).toContainText("pass", { timeout: 90_000 });
    await expect(row("sonnet")).toHaveClass(/differs/);
    await expect(row("sonnet")).toContainText("differs: executor argv for claude-code");
    await expect(row("opus")).not.toHaveClass(/differs/);

    const cmp = await api<{ tasks: { rows: { configuration: string; comparable: boolean; differs: string[] }[] }[] }>(
      "/factories/default/benchmarks/implementation-bench/trials",
    );
    expect(cmp.body.tasks[0].rows).toEqual([
      expect.objectContaining({ configuration: "sonnet", comparable: false, differs: ["executor argv for claude-code"] }),
      expect.objectContaining({ configuration: "opus", comparable: true }),
    ]);

    // The run view links back to its trial.
    await row("sonnet").getByRole("link").first().click();
    await expect(page.getByTestId("run-trial")).toContainText("implementation-bench");
    await expect(page.getByTestId("run-trial")).toContainText("configuration sonnet");
  } finally {
    await api("/factories/default/executors/claude-code", {
      method: "PUT",
      body: JSON.stringify({ argv: ["/bin/sh", script] }),
    });
  }
});

async function cancel(id: string) {
  const r = await api(`/factories/payments/runs/${id}/cancel`, { method: "POST" });
  expect(r.status).toBe(200);
}

test("the guides open from the nav and from a page's help button", async ({ page }) => {
  await signIn(page, "/console/#/factories/default/runs", "Runs");
  await page.getByRole("button", { name: /^Help: Choosing repositories/ }).click();
  const help = page.getByRole("dialog");
  await expect(help.getByRole("heading", { name: "Deferred repositories: choose per run" })).toBeVisible();
  await help.getByRole("link", { name: "Open the full guide" }).click();
  await expect(page).toHaveURL(/#\/docs\/repositories\/deferred-repositories-choose-per-run$/);
  await expect(page.getByRole("heading", { name: "Point a run at any repository", level: 1 })).toBeVisible();

  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Docs" }).click();
  await expect(page.getByRole("heading", { name: "Docs", exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Start a feature in a new repository" }).click();
  await expect(page.getByText("Not designed yet.")).toBeVisible();

  // The index's search finds a section, and a guide's diagrams draw under the console's policy.
  await page.getByRole("link", { name: "All guides" }).click();
  await page.getByLabel("Search the guides").fill("forkNamespace");
  await page.getByRole("region", { name: "Search results" }).getByRole("link", { name: /Let Forge fork/ }).click();
  await expect(page).toHaveURL(/#\/docs\/push-and-pull-requests\/let-forge-fork$/);
  await page.getByRole("navigation", { name: "Guides" }).getByRole("link", { name: "How Forge works" }).click();
  await expect(page.getByRole("navigation", { name: "On this page" }).getByRole("link", { name: "A run" })).toBeVisible();
  const diagram = page.getByRole("group", { name: "Diagram" }).first();
  await expect(diagram.locator("[data-diagram=ready] svg")).toBeVisible();
  await expect(diagram).toContainText("forge serve");
});

test("Work on a repo finds a repository, allows it in factory.yaml, and starts a run on it", async ({ page }) => {
  // A fake GitHub API: the token's own repositories and a search.
  const repo = (owner: string, name: string, description: string) => ({
    name,
    owner: { login: owner },
    private: name === "gadgets",
    default_branch: "main",
    description,
    html_url: `https://github.com/${owner}/${name}`,
    permissions: { push: true },
  });
  const hub: Server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    res.setHeader("Content-Type", "application/json");
    if (url.pathname === "/user/repos") res.end(JSON.stringify([repo("acme", "widgets", "The widgets"), repo("acme", "gadgets", "Gadgets for widgets")]));
    else if (url.pathname === "/search/repositories") res.end(JSON.stringify({ items: [repo("someone", "gadget-kit", "A kit")] }));
    else if (url.pathname === "/user") res.end(JSON.stringify({ login: "e2e" }));
    else {
      res.statusCode = 404;
      res.end(JSON.stringify({ message: "Not Found" }));
    }
  });
  await new Promise<void>((r) => hub.listen(0, "127.0.0.1", () => r()));
  const hubUrl = `http://127.0.0.1:${(hub.address() as { port: number }).port}`;
  const { factory, root } = e2eState();
  const yamlPath = join(factory, "factory.yaml");
  const original = readFileSync(yamlPath, "utf8");
  const put = await api("/code-hosts/github.com", {
    method: "PUT",
    body: JSON.stringify({ kind: "github", apiUrl: hubUrl, cloneUrl: `file://${root}/srv/{owner}/{name}.git`, auth: { token: { secretName: "GITHUB_TOKEN" } } }),
  });
  expect(put.status).toBe(201);
  let runId = "";
  try {
    await signIn(page);
    await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Work on a repo" }).click();
    await expect(page.getByRole("heading", { name: "Work on a repository", exact: true })).toBeVisible();
    await page.getByLabel("Factory", { exact: true }).selectOption({ label: "default" });
    await page.getByRole("button", { name: "Choose repository", exact: true }).click();
    const chooser = page.getByRole("dialog", { name: "Choose repository" });
    const list = chooser.getByRole("list", { name: "Repositories" });
    // An empty search lists what the token reaches, with the policy's answer.
    await expect(list.getByRole("button", { name: /acme\/widgets/ })).toContainText("listed in factory.yaml repositories");
    await chooser.getByLabel("Search github.com").fill("gadget");
    await expect(list.getByRole("button", { name: /someone\/gadget-kit/ })).toBeVisible();
    const gadgets = list.getByRole("button", { name: /acme\/gadgets/ });
    await expect(gadgets).toContainText("Needs approval");
    await gadgets.click();
    // Allowing it writes factory.yaml's repository policy.
    await chooser.getByRole("button", { name: "Allow this repository" }).click();
    await expect(chooser).toBeHidden();
    const saved = parse(readFileSync(yamlPath, "utf8"));
    const previousAllow = parse(original)["x-forge"]?.repositoryPolicy?.allow ?? [];
    expect(saved["x-forge"].repositoryPolicy.allow).toEqual([...previousAllow, "github.com/acme/gadgets"]);
    await page.getByLabel("Intent").fill("Add a gadget counter");
    await page.getByLabel("Base branch (optional)").fill("main");
    await page.getByRole("button", { name: "Start the run" }).click();
    await expect(page).toHaveURL(/#\/factories\/default\/runs\/run_/);
    runId = decodeURIComponent(page.url().split("/runs/")[1]);
    const run = await api<{ intent: string; repositories: { host?: string; owner: string; name: string; base?: string }[] }>(`/factories/default/runs/${runId}`);
    expect(run.body.intent).toBe("Add a gadget counter");
    expect(run.body.repositories.find((r) => r.name === "gadgets")).toMatchObject({ host: "github.com", owner: "acme" });
  } finally {
    if (runId) await api(`/factories/default/runs/${runId}/cancel`, { method: "POST" });
    await api("/code-hosts/github.com", { method: "DELETE" });
    writeFileSync(yamlPath, original);
    hub.close();
  }
});

test("Agent Readiness changes repositories with explicit approval and keeps the previous choice on dismissal", async ({ page }) => {
  const widgets = "github.com/acme/widgets";
  const gadgets = "github.com/acme/gadgets";
  const deny = ["github.com/acme/blocked"];
  const source = [
    "x-forge:",
    "  repositoryPolicy:",
    "    allow:",
    `      - ${widgets}`,
    "    deny:",
    `      - ${deny[0]}`,
  ].join("\n");
  const etag = '"factory-e2e"';
  const writes: string[] = [];
  let saved = false;
  const searchesAfterSave: string[] = [];

  await page.route("**/factories/default/tree?source=true", (route) =>
    route.fulfill({ json: { factory: { source, etag } } }),
  );
  await page.route("**/factories/default/tree/factory", async (route) => {
    expect(route.request().method()).toBe("PUT");
    expect(route.request().headers()["if-match"]).toBe(etag);
    const { content } = route.request().postDataJSON();
    writes.push(content);
    if (writes.length === 1) {
      await route.fulfill({ status: 422, json: { detail: "The factory file could not be saved." } });
      return;
    }
    saved = true;
    await route.fulfill({ json: { etag: '"factory-saved"' } });
  });
  await page.route("**/factories/default/repository-search?*", (route) => {
    const query = new URL(route.request().url()).searchParams.get("q") ?? "";
    if (saved) {
      searchesAfterSave.push(query);
      if (query === "acme/gadgets" && searchesAfterSave.filter((value) => value === query).length === 1) {
        return route.fulfill({ status: 503, json: { detail: "Repository access could not be checked." } });
      }
    }
    return route.fulfill({
      json: {
        host: "github.com",
        kind: "github",
        query,
        credential: "token",
        forgeCanPush: true,
        policy: { declared: true, allow: saved ? [widgets, gadgets] : [widgets], deny },
        repositories: [
          { name: "widgets", allowed: true, reason: `allowed by ${widgets}` },
          { name: "gadgets", allowed: saved, reason: saved ? `allowed by ${gadgets}` : "no allow pattern matches" },
          { name: "blocked", allowed: false, reason: `denied by ${deny[0]} in x-forge.repositoryPolicy.deny` },
        ].map((repo) => ({ host: "github.com", owner: "acme", private: true, defaultBranch: "main", ...repo }))
          .filter((repo) => !query || `${repo.owner}/${repo.name}`.includes(query)),
        notes: [],
      },
    });
  });

  await signIn(page, "/console/#/agent-readiness?factory=default", "Agent Readiness");
  const dialog = page.getByRole("dialog", { name: "Choose repository" });
  const repositories = dialog.getByRole("list", { name: "Repositories" });
  const assessment = page.getByRole("region", { name: "Assessment scope" });
  const change = page.getByRole("button", { name: "Change repository", exact: true });
  const allow = dialog.getByRole("button", { name: "Allow this repository" });
  const gadgetRow = repositories.getByRole("button", { name: /acme\/gadgets/ });

  await page.getByRole("button", { name: "Choose repository", exact: true }).click();
  await expect(repositories.getByRole("button", { name: /acme\/widgets/ })).toBeVisible();
  const search = dialog.getByLabel("Search github.com");
  await search.press("ArrowDown");
  await search.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(assessment).toContainText(widgets);

  await change.click();
  const blocked = repositories.getByRole("button", { name: /acme\/blocked/ });
  await expect(blocked).toContainText("Blocked by policy");
  await blocked.click();
  await expect(dialog.getByRole("link", { name: "Review deny rules" })).toBeVisible();
  await expect(allow).toHaveCount(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await expect(assessment).toContainText(widgets);
  await expect(change).toBeFocused();

  await change.click();
  await expect(gadgetRow).toContainText("Needs approval");
  await gadgetRow.press("Enter");
  await expect(allow).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(assessment).toContainText(widgets);
  expect(writes).toEqual([]);

  await change.click();
  await gadgetRow.click();
  await allow.click();
  await expect(dialog.getByRole("alert")).toContainText("The factory file could not be saved.");
  await expect(allow).toBeEnabled();
  expect(writes).toHaveLength(1);
  await allow.click();
  const recheck = dialog.getByRole("button", { name: "Recheck access" });
  await expect(dialog.getByRole("alert")).toContainText("Repository access could not be checked.");
  await expect(recheck).toBeEnabled();
  expect(writes).toHaveLength(2);
  await recheck.click();
  await expect(dialog).toBeHidden();
  await expect(assessment).toContainText(gadgets);
  expect(searchesAfterSave.filter((query) => query === "acme/gadgets")).toHaveLength(2);
  expect(writes).toHaveLength(2);
  for (const content of writes) {
    expect(parse(content)["x-forge"].repositoryPolicy).toEqual({ allow: [widgets, gadgets], deny });
  }

  await change.click();
  const recent = dialog.getByRole("list", { name: "Recent" });
  await recent.getByRole("button", { name: /acme\/widgets/ }).press("Enter");
  await expect(dialog).toBeHidden();
  await expect(assessment).toContainText(widgets);
  expect(writes).toHaveLength(2);
});

test("Agent Readiness rechecks configuration and discards reports from a changed scope", async ({ page }) => {
  await page.route("**/factories/default/repository-search?*", (route) =>
    route.fulfill({
      json: {
        host: "github.com",
        kind: "github",
        query: new URL(route.request().url()).searchParams.get("q") ?? "",
        credential: "token",
        forgeCanPush: true,
        policy: { declared: true, allow: ["github.com/acme/widgets"], deny: [] },
        repositories: [
          { host: "github.com", owner: "acme", name: "widgets", private: true, defaultBranch: "main", allowed: true, reason: "listed in factory.yaml repositories" },
        ],
        notes: [],
      },
    }),
  );

  let scans = 0;
  let finishOldScan!: () => void;
  const oldScan = new Promise<void>((resolve) => { finishOldScan = resolve; });
  await page.route("**/factories/default/agent-readiness?*", async (route) => {
    const query = new URL(route.request().url()).searchParams;
    expect(route.request().method()).toBe("GET");
    expect(query.get("worker")).toBe("implementer");
    expect(query.get("host")).toBe("github.com");
    expect(query.get("owner")).toBe("acme");
    expect(query.get("name")).toBe("widgets");
    expect(query.get("budget")).toBe("4096");
    if (query.get("directory") === "packages/api") {
      return route.fulfill({ status: 422, json: { detail: "Could not read packages/api." } });
    }
    const scan = ++scans;
    if (scan === 4) await oldScan;
    const passed = scan % 2 === 0;
    const revision = String(scan).repeat(40);
    await route.fulfill({
      json: {
        revision,
        fingerprint: revision,
        worker: "implementer",
        harness: "codex",
        directory: "",
        budget: 4096,
        tokens: passed ? 801 : 5197,
        status: passed ? "pass" : "fail",
        checks: [
          {
            id: "startup-budget",
            title: "Startup budget",
            required: true,
            status: passed ? "pass" : "fail",
            evidence: [passed ? "Startup instructions fit." : "Startup instructions exceed the configured budget."],
            fix: passed ? "" : "Move the troubleshooting guide into an on-demand file.",
            sources: [
              { path: "AGENTS.md", mode: "startup", tokens: passed ? 801 : 5197 },
              { path: "docs/troubleshooting.md", mode: "on-demand", tokens: 2400 },
            ],
          },
        ],
      },
    });
  });
  await signIn(page, "/console/#/work?factory=default&repo=github.com%2Facme%2Fwidgets", "Work on a repository");
  const main = page.getByRole("main");
  await main.getByRole("link", { name: "Check agent readiness" }).click();
  await expect(main.getByRole("heading", { name: "Agent Readiness", exact: true })).toBeVisible();
  await main.getByLabel("Worker", { exact: true }).selectOption("implementer");
  await main.getByRole("button", { name: "Check readiness", exact: true }).click();
  const results = main.getByRole("region", { name: "Configuration results" });
  await expect(results).toContainText("Configuration failed");
  await expect(results).toContainText("5,197 / 4,096 budget");
  await expect(results).toContainText("Move the troubleshooting guide into an on-demand file.");
  await expect(results.getByRole("list", { name: "Startup sources" })).toContainText("AGENTS.md");
  await expect(results.getByRole("list", { name: "On demand sources" })).toContainText("docs/troubleshooting.md");

  const recheck = main.getByRole("button", { name: "Recheck readiness" });
  await recheck.click();
  await expect(results).toContainText("Configuration passed");
  const changes = results.getByRole("region", { name: "Changes since the previous check" });
  await expect(changes).toContainText("Resolved · Startup budget");
  await expect(changes).toContainText("4,396 fewer estimated startup tokens");
  await expect(changes).toContainText("1".repeat(40));
  await recheck.click();
  await expect(changes).toContainText("Regressed · Startup budget");

  try {
    await recheck.click();
    await expect.poll(() => scans).toBe(4);
    await expect(main.getByRole("progressbar", { name: "Checking agent readiness" })).toBeVisible();
    await expect(results).toBeHidden();
    await main.getByLabel("Repository-relative directory").fill("packages/api");
    await expect(main.getByRole("progressbar", { name: "Checking agent readiness" })).toBeHidden();
    await main.getByRole("button", { name: "Check readiness", exact: true }).click();
    await expect(main.getByRole("alert")).toContainText("Could not read packages/api.");
  } finally {
    finishOldScan();
  }
  await expect(results).toBeHidden();
  await expect(main.getByRole("link", { name: "Work on this repository" })).toHaveAttribute("href", /repo=github.com%2Facme%2Fwidgets/);
});

test("the repository dialog keeps approval visible on a phone and distinguishes GitHub access errors", async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await page.route("**/factories/default/repository-search?*", (route) => {
    const query = new URL(route.request().url()).searchParams.get("q") ?? "";
    const denied = query === "private";
    return route.fulfill({
      json: {
        host: "github.com", kind: "github", query, credential: "token", forgeCanPush: false,
        policy: { declared: true, allow: [], deny: [] },
        notes: denied ? ["github.com answered 403: access denied"] : [],
        repositories: denied ? [] : Array.from({ length: 30 }, (_, i) => ({
          host: "github.com", owner: "acme", name: `project-${i}`, private: false, allowed: false,
          reason: "No allow pattern matches",
        })),
      },
    });
  });
  await signIn(page, "/console/#/work?factory=default", "Work on a repository");
  await page.getByRole("button", { name: "Choose repository", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Choose repository" });
  const search = dialog.getByLabel("Search github.com");
  await expect(search).toBeFocused();
  await search.fill("private");
  await expect(dialog).toContainText("403");
  await expect(dialog).toContainText("GitHub App");
  await expect(dialog.getByRole("button", { name: "Allow this repository" })).toHaveCount(0);
  await search.clear();
  await dialog.getByRole("button", { name: /acme\/project-29/ }).click();
  await expect(dialog.getByRole("button", { name: "Allow this repository" })).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeInViewport({ ratio: 1 });
  await expect(dialog).toHaveJSProperty("scrollLeft", 0);
  expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
});
