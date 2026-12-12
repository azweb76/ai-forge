// Phase 4 (and phase 6's score display) done-when checks in a browser: the console lists a phase 2 run, follows its log while the
// stage runs, answers the gate so the run advances, saves a worker prompt, keeps an editor's
// newer version (412), shows an invalid blueprint's diagnostics, refuses a cross-site form post,
// and lists the runner that registered. See design/phases/04-console.md. Phase 4b: a second
// factory opens at /console/f/payments/runs and the header switches back to default. Phase 5: a
// signed Sentry delivery shows on Deliveries with its matched automation and the run it opened.
// Phase 7: two configurations of the reference suite's task run from its pinned commit and are
// judged, and the comparison marks the trial that ran a different executor argv. The MUI console
// follows the system color scheme until a light or dark pick, which it keeps across reloads.
import { expect, test, type Page } from "@playwright/test";
import { createHmac } from "node:crypto";
import { cpSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { join } from "node:path";
import { api, e2eState } from "./env";

test.describe.configure({ mode: "serial" });

/** Signs in at `path`. Once the payments test has added a second factory, a path without a
 * factory lands on the factory list, so later tests name `/console/f/default/runs`. */
async function signIn(page: Page, path = "/console/") {
  await page.goto(path);
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Runs", exact: true })).toBeVisible();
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
  const row = page.getByRole("table", { name: "Runs" }).getByRole("row").filter({ hasText: runId });
  await expect(row).toBeVisible();
  await row.getByRole("link", { name: runId }).click();
  await expect(page.getByRole("heading", { name: new RegExp(`Run ${runId}`) })).toBeVisible();

  // The intake script prints one line a second for fifteen seconds; the log grows while it runs.
  const log = page.getByTestId("session-log");
  await expect(log).toContainText("intake line 1");
  const sessions = page.getByRole("table", { name: "Sessions" });
  await expect(sessions.getByRole("row").filter({ hasText: "intake" })).toContainText("running");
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
  await page.getByRole("link", { name: "Runners", exact: true }).click();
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
  await page.getByRole("link", { name: "Factory", exact: true }).click();
  await page.getByRole("link", { name: "workers/implementer", exact: true }).click();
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
  await page.getByRole("link", { name: "Blueprint", exact: true }).click();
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

test("a second factory opens from its URL, and the switcher moves to default", async ({ page }) => {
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

  await page.goto("/console/f/payments/runs");
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Runs", exact: true })).toBeVisible();
  await expect(page).toHaveURL(/#\/f\/payments\/runs$/);
  const switcher = page.getByRole("combobox", { name: "Factory" });
  await expect(switcher).toHaveValue("payments");
  const runs = page.getByRole("table", { name: "Runs" });
  await expect(runs.getByRole("row").filter({ hasText: run.body.id })).toBeVisible();

  await switcher.selectOption("default");
  await expect(page).toHaveURL(/#\/f\/default\/runs$/);
  await expect(page.getByRole("heading", { name: "Runs", exact: true })).toBeVisible();
  await expect(runs.getByRole("row").filter({ hasText: run.body.id })).toHaveCount(0);
  await expect(runs.getByRole("row").nth(1)).toBeVisible();

  // With two factories, signing in without a factory in the URL lists them.
  await page.goto("/console/");
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  const list = page.getByRole("table", { name: "Factories" });
  await expect(list.getByRole("link", { name: "payments" })).toBeVisible();
  await expect(list.getByRole("link", { name: "default" })).toBeVisible();
  await cancel(run.body.id);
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

  await page.goto("/console/f/default/deliveries");
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Deliveries", exact: true })).toBeVisible();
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
  await signIn(page, "/console/f/default/runs");
  await page.getByRole("link", { name: "Benchmarks" }).click();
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
  await signIn(page, "/console/f/default/runs");
  await page.getByRole("button", { name: /^Help: Choosing repositories/ }).click();
  const help = page.getByRole("dialog");
  await expect(help.getByRole("heading", { name: "Deferred repositories: choose per run" })).toBeVisible();
  await help.getByRole("link", { name: "Open the full guide" }).click();
  await expect(page).toHaveURL(/#\/f\/default\/docs\/repositories\/deferred-repositories-choose-per-run$/);
  await expect(page.getByRole("heading", { name: "Point a run at any repository", level: 1 })).toBeVisible();

  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Docs" }).click();
  await expect(page.getByRole("heading", { name: "Docs", exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Start a feature in a new repository" }).click();
  await expect(page.getByRole("heading", { name: "What phase 10 adds" })).toBeVisible();
});
