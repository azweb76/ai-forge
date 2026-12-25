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
import { createHmac } from "node:crypto";
import { cpSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { join } from "node:path";
import { parse } from "yaml";
import type { Schemas } from "../src/api/client";
import { api, e2eState } from "./env";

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
  await gate.getByLabel("Gate answer").fill("approved");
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
  const source = page.getByLabel("Markdown source");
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
  expect(put.status).toBe(410);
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
    await expect(page.locator('meta[name="color-scheme"]')).toHaveAttribute("content", "light dark");
    await expect(html).toHaveClass(/\bdark\b/);
    await expect(page.locator("body")).toHaveCSS("background-color", "rgb(18, 18, 18)");
    await expect(page.getByRole("button", { name: "Match the system" })).toHaveAttribute("aria-pressed", "true");
    const light = page.getByRole("button", { name: "Light", exact: true });
    await light.focus();
    await page.evaluate(() => {
      document.body.dataset.themeColorTransitions = "0";
      document.addEventListener("transitionrun", (event) => {
        if (event.propertyName.includes("color")) {
          const count = Number(document.body.dataset.themeColorTransitions);
          document.body.dataset.themeColorTransitions = String(count + 1);
        }
      });
    });
    await light.press("Enter");
    await expect(html).toHaveClass(/\blight\b/);
    await expect(html).toHaveCSS("color-scheme", "light only");
    await expect(page.locator("body")).toHaveCSS("background-color", "rgb(244, 246, 248)");
    await expect(page.locator(".MuiPaper-root").first()).toHaveCSS("background-color", "rgb(255, 255, 255)");
    await page.evaluate(() => new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    }));
    await expect(page.locator("body")).toHaveAttribute("data-theme-color-transitions", "0");
    // InitColorSchemeScript applies the saved pick before the page paints, under the page's policy.
    await page.reload();
    await expect(html).toHaveClass(/\blight\b/);
    await expect(page.getByRole("button", { name: "Light", exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator("body")).toHaveCSS("background-color", "rgb(244, 246, 248)");
    await page.emulateMedia({ colorScheme: "light" });
    await expect(light).toHaveAttribute("aria-pressed", "true");
    await expect(html).toHaveClass(/\blight\b/);
    await page.emulateMedia({ colorScheme: "dark" });
    await expect(light).toHaveAttribute("aria-pressed", "true");
    await expect(html).toHaveClass(/\blight\b/);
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
  await page.getByLabel("Description").fill("Reviews the change.");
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

test("GitHub App setup links to private registration with only delivery permissions", async ({ page }) => {
  await signIn(page);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Access" }).click();
  const hosts = page.getByRole("region", { name: "Code hosts" });
  await hosts.getByRole("row").filter({ hasText: "github.com" }).getByRole("button", { name: "Edit" }).click();
  await hosts.getByLabel("Authentication method").selectOption("githubApp");
  const link = hosts.getByRole("link", { name: "Create GitHub App" });
  await expect(link).toBeVisible();
  await expect(link).toHaveAttribute("target", "_blank");
  const registration = new URL((await link.getAttribute("href"))!);
  expect(registration.origin + registration.pathname).toBe("https://github.com/settings/apps/new");
  expect(Object.fromEntries(registration.searchParams)).toEqual({
    description: expect.any(String),
    contents: "write",
    pull_requests: "write",
    public: "false",
    request_oauth_on_install: "false",
    webhook_active: "false",
  });
  await expect(hosts.getByLabel("GitHub App ID")).toBeVisible();
  await expect(hosts.getByLabel("Private key secret name")).toBeVisible();
});

test("an admin registers a code host on Access, and a factory shows Contributions", async ({ page }) => {
  await signIn(page);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Access" }).click();
  const hosts = page.getByRole("region", { name: "Code hosts" });
  await expect(hosts.getByRole("table", { name: "Code hosts" })).toContainText("github.com");
  await hosts.getByRole("button", { name: "Add code host" }).click();
  await hosts.getByLabel("Repository hostname", { exact: true }).fill("git.e2e.test");
  await hosts.getByLabel("Code host platform").selectOption("git");
  await hosts.getByLabel("Authentication method").selectOption("token");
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
  await go(page, "#/factories/default/settings");
  await expect(page.getByRole("tab", { name: "General" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "Changes" })).toHaveCount(0);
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

test("benchmark trials compare per configuration", async ({ page }) => {
  // Each trial uses the built-in runner for its stage and judge sessions.
  test.setTimeout(360_000);
  await signIn(page, "/console/#/factories/default/benchmarks", "Benchmarks");
  await page.getByRole("table", { name: "Suites" }).getByRole("link", { name: "Implementation bench" }).click();
  await expect(page.getByRole("heading", { name: "Implementation bench" })).toBeVisible();

  const start = async (configuration: string) => {
    await page.getByLabel("Benchmark task").selectOption("dry-run-flag");
    await page.getByLabel("Benchmark configuration").selectOption(configuration);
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

  await row("sonnet").getByRole("link").first().click();
  await expect(page.getByTestId("run-trial")).toContainText("implementation-bench");
  await expect(page.getByTestId("run-trial")).toContainText("configuration sonnet");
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
  await page.getByLabel("Search the guides").fill("publish");
  await page.getByRole("region", { name: "Search results" }).getByRole("link", { name: /Review and publish changes/ }).click();
  await expect(page).toHaveURL(/#\/docs\/push-and-pull-requests\/review-and-publish-changes$/);
  await page.getByRole("navigation", { name: "Guides" }).getByRole("link", { name: "How Forge works" }).click();
  await expect(page.getByRole("navigation", { name: "On this page" }).getByRole("link", { name: "A run" })).toBeVisible();
  const diagram = page.getByRole("group", { name: "Diagram" }).first();
  await expect(diagram.locator("[data-diagram=ready] svg")).toBeVisible();
  await expect(diagram).toContainText("forge serve");
});

test("Work on a repo shows only factory repositories and never edits the list", async ({ page }) => {
  const { factory } = e2eState();
  const yamlPath = join(factory, "factory.yaml");
  const original = readFileSync(yamlPath, "utf8");
  await page.route("**/factories/default/repository-search?*", (route) => {
    expect(new URL(route.request().url()).searchParams.has("discover")).toBe(false);
    return route.fulfill({ json: {
      host: "github.com", kind: "github", credential: "none", notes: [],
      repositories: [
        { host: "github.com", owner: "acme", name: "widgets", allowed: true, reason: "Listed" },
        { host: "github.com", owner: "acme", name: "gadgets", allowed: false, reason: "Unlisted" },
      ],
    } });
  });
  await signIn(page);
  await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Work on a repo" }).click();
  await page.getByLabel("Factory", { exact: true }).selectOption({ label: "default" });
  await page.getByRole("button", { name: "Choose repository", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Choose repository" });
  const list = picker.getByRole("list", { name: "Repositories" });
  await expect(list.getByRole("button", { name: /acme\/widgets/ })).toBeVisible();
  await expect(list.getByRole("button", { name: /acme\/gadgets/ })).toHaveCount(0);
  await list.getByRole("button", { name: /acme\/widgets/ }).click();
  await expect(picker).toBeHidden();
  for (const name of ["Run request", "Base branch (optional)"]) {
    const input = page.getByRole("textbox", { name, exact: true });
    await input.focus();
    const gapCoversLabel = await input.evaluate((field) => {
      const root = field.closest(".MuiTextField-root");
      const label = root?.querySelector("label")?.getBoundingClientRect();
      const gap = root?.querySelector("fieldset > legend")?.getBoundingClientRect();
      return Boolean(label && gap && gap.left <= label.left && gap.right >= label.right);
    });
    expect(gapCoversLabel, `Focus outline leaves room for ${name}`).toBe(true);
  }
  expect(readFileSync(yamlPath, "utf8")).toBe(original);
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

const activityAt = "2025-06-01T12:00:00Z";
const activitySummary: Schemas["RunSummary"] = {
  id: "run_activity",
  factory: "default",
  status: "running",
  intent: "Check the console run activity",
  stage: "assess",
  stageVisits: 1,
  createdAt: activityAt,
  updatedAt: activityAt,
};
const activitySession: Schemas["SessionView"] = {
  id: "ses_assess",
  kind: "stage",
  visit: 1,
  stage: "assess",
  status: "ready",
  attempt: 0,
  runner: "linux",
  createdAt: activityAt,
};

function activityRun(sessions: Schemas["SessionView"][], overrides: Partial<Schemas["Run"]> = {}): Schemas["Run"] {
  return {
    ...activitySummary,
    snapshot: { hash: "fixture", root: "/fixture" },
    budget: { stageVisits: 1, maxStageVisits: 8, elapsedMinutes: 1, maxWallClockMinutes: 60, maxAttemptsPerVisit: 3 },
    repositories: [],
    visits: [{ seq: 1, scope: "blueprint", stage: "assess", worker: "reviewer", mode: "inline", status: "active", attempts: 0, artifacts: [], gates: [], scores: [] }],
    sessions,
    openGates: [],
    scores: [],
    scoring: [],
    ...overrides,
  };
}

function activityFactoryStatus(unserved: string[], factory = "default"): Schemas["FactoryStatusDetail"] {
  return {
    factory,
    displayName: factory,
    enabled: true,
    health: "healthy",
    reasons: [],
    runs: { running: 1, gated: 0, failed24h: 0, done24h: 0 },
    gates: { open: 0 },
    queue: { ready: 1 },
    runners: { machinesOnline: unserved.length ? 0 : 1, endpoints: 1, unserved },
    intake: { deliveries24h: 0, failed24h: 0, refused24h: 0 },
    scores: { judged7d: 0, passed7d: 0, blockedRuns: 0 },
    definition: { valid: true },
    thresholds: { gateMinutes: 60, readyMinutes: 10, failureHours: 24 },
    computedAt: new Date().toISOString(),
    series: [],
    needs: [],
    forge: { name: "Fixture", api: "", version: "fixture", serverPhase: 11, builtPhases: [11] },
  };
}

/** Exercise the console without a real run, runner, or credential. */
async function mockActivityApi(page: Page) {
  await page.route(/\/(?:factories|fleet|forge-links|sessions)(?:\/|\?|$)/, (route) =>
    route.fulfill({ status: 404, json: { detail: "No fixture for this endpoint" } }),
  );
  await page.route("**/factories", (route) =>
    route.fulfill({
      json: {
        admin: false,
        factories: ["default", "payments"].map((id) => ({
          id, displayName: id, sourceKind: "dir", source: "/fixture", enabled: true, createdAt: activityAt, updatedAt: activityAt,
        })),
      } satisfies Schemas["FactoryList"],
    }),
  );
  await page.route("**/fleet", (route) =>
    route.fulfill({
      json: {
        forge: activityFactoryStatus([]).forge,
        admin: false,
        strip: { factories: 2, machinesOnline: 1, leases: 0 },
        factories: [],
        needs: [],
      } satisfies Schemas["Fleet"],
    }),
  );
  await page.route("**/forge-links", (route) => route.fulfill({ json: { links: [] } }));
}

async function openActivityPage(page: Page, hash: string) {
  await page.goto(`/console/${hash}`);
  await page.getByLabel("Operator token").fill("fixture-operator");
  await page.getByRole("button", { name: "Sign in" }).click();
}

test("Current activity reports a runner shortage only with current evidence from the run's factory", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.clock.install();
  await mockActivityApi(page);
  let status: Schemas["FactoryStatusDetail"] | undefined = activityFactoryStatus(["linux"]);
  await page.route("**/factories/default/status", (route) =>
    status
      ? route.fulfill({ json: { ...status, computedAt: new Date().toISOString() } })
      : route.fulfill({ status: 503, json: { detail: "Factory status temporarily unavailable" } }),
  );
  const intake: Schemas["SessionView"] = { ...activitySession, id: "ses_intake", stage: "intake" };
  const initial = activityRun([intake], { stage: "intake" });
  initial.visits = [{ ...initial.visits[0], stage: "intake", worker: "foreman" }];
  await page.route(`**/factories/default/runs/${activitySummary.id}`, (route) =>
    route.fulfill({ json: initial }),
  );
  await page.route(`**/sessions/${intake.id}/log?*`, (route) =>
    route.fulfill({ json: { sessionId: intake.id, status: "ready", chunks: [], last: 0 } satisfies Schemas["SessionLog"] }),
  );

  await openActivityPage(page, `#/factories/default/runs/${activitySummary.id}`);
  const activity = page.getByRole("region", { name: "Current activity" });
  const shortage = activity.getByText("No online machine serves default/linux.");
  await expect(activity.getByText("Waiting for a runner")).toBeVisible();
  await expect(shortage).toBeVisible();
  await expect(activity).toContainText("foreman");
  await expect(activity.getByText("Execution has not started.")).toBeVisible();
  await expect(activity.getByRole("link", { name: "View runners" })).toHaveAttribute("href", "#/factories/default/runners");
  await expect(activity.getByRole("link", { name: "View runners" })).toBeInViewport();
  await expect(page.getByTestId("session-log")).toContainText("Execution has not started for this session.");
  const intakeRow = page.getByRole("table", { name: "Sessions" }).getByRole("row").filter({ hasText: intake.id });
  await expect(intakeRow.getByRole("cell", { name: "0", exact: true })).toBeVisible();

  // Each update begins with the proven shortage, so the assertion waits for the new evidence.
  for (const next of [activityFactoryStatus([]), undefined, activityFactoryStatus(["linux"], "payments")]) {
    status = next;
    await page.clock.fastForward(5000);
    await expect(shortage).toBeHidden();
    await expect(activity.getByText("Waiting for a runner")).toBeVisible();
    status = activityFactoryStatus(["linux"]);
    await page.clock.fastForward(5000);
    await expect(shortage).toBeVisible();
  }

  // Hold the next status response so the last observation ages out while the run is still ready.
  let respond: (() => Promise<void>) | undefined;
  await page.route("**/factories/default/status", (route) => {
    respond = () => route.fulfill({ json: activityFactoryStatus([]) });
  }, { times: 1 });
  await page.clock.fastForward(5000);
  await expect.poll(() => Boolean(respond)).toBe(true);
  await page.clock.fastForward(5000);
  await expect(shortage).toBeHidden();
  await expect(activity.getByText("Waiting for a runner")).toBeVisible();
  await respond?.();
});

test("Current activity keeps retry, routing, gate and scoring states independent of the selected log", async ({ page }) => {
  await mockActivityApi(page);
  const previous: Schemas["SessionView"] = {
    ...activitySession, id: "ses_intake", stage: "intake", status: "finished", attempt: 1,
  };
  const retried: Schemas["SessionView"] = {
    ...activitySession, runner: undefined, attempt: 1, machine: "previous-machine", claimedAt: activityAt,
    error: "Workspace preparation failed",
  };
  let run = activityRun([previous, { ...activitySession, runner: undefined, error: "Platform unavailable" }]);
  await page.route(`**/factories/default/runs/${activitySummary.id}`, (route) => route.fulfill({ json: run }));
  await page.route("**/factories/default/status", (route) => route.fulfill({ json: activityFactoryStatus([]) }));
  await page.route("**/sessions/*/log?*", (route) => {
    const url = new URL(route.request().url());
    const id = url.pathname.split("/")[2];
    const session = run.sessions.find((candidate) => candidate.id === id);
    const chunks = id === previous.id && url.searchParams.get("after") === "0"
      ? [{ seq: 1, attempt: 1, text: "Intake fixture log", createdAt: activityAt }]
      : [];
    return route.fulfill({ json: { sessionId: id, status: session?.status ?? "ready", chunks, last: chunks.length } satisfies Schemas["SessionLog"] });
  });

  await openActivityPage(page, `#/factories/default/runs/${activitySummary.id}`);
  const activity = page.getByRole("region", { name: "Current activity" });
  const sessionRow = page.getByRole("table", { name: "Sessions" }).getByRole("row").filter({ hasText: activitySession.id });
  await expect(activity.getByText("Waiting for a runner")).toBeVisible();
  await expect(activity).toContainText("host");
  await expect(sessionRow).toContainText(/Last claim refusal:\s*Platform unavailable/);
  await page.getByRole("button", { name: `Show the log of ${previous.id}` }).click();
  const log = page.getByTestId("session-log");
  await expect(log).toContainText("Intake fixture log");

  run = activityRun([previous, retried]);
  await expect(activity.getByText("Waiting to retry")).toBeVisible();
  await expect(sessionRow).toContainText(/Last reported issue:\s*Workspace preparation failed/);
  await expect(activity).not.toContainText("previous-machine");

  const preparing: Schemas["SessionView"] = {
    ...activitySession, status: "preparing", attempt: 2, machine: "linux-machine", claimedAt: activityAt,
  };
  run = activityRun([previous, preparing]);
  await expect(activity.getByText("Preparing on linux-machine")).toBeVisible();
  await expect(activity).not.toContainText("Workspace preparation failed");

  run = activityRun([previous, { ...preparing, status: "running", startedAt: activityAt }]);
  await expect(activity.getByText("Executing on linux-machine")).toBeVisible();

  const finished: Schemas["SessionView"] = { ...preparing, status: "finished", finishedAt: activityAt };
  const running: Schemas["SessionView"] = { ...preparing, status: "running", startedAt: activityAt };
  const routing: Schemas["SessionView"] = { ...running, id: "ses_route", kind: "routing" };
  const scorer: Schemas["SessionView"] = { ...running, id: "ses_judge", kind: "scorer" };
  run = activityRun([previous, finished, routing, scorer]);
  run.visits = [{ ...run.visits[0], status: "routing" }];
  await expect(activity.getByText("Choosing the next stage")).toBeVisible();

  const gate = { visit: 1, stage: "assess", name: "approve", prompt: "Approve these changes?", outputs: "approval" };
  run = activityRun([previous, finished, scorer], { status: "gated", openGates: [gate] });
  run.visits = [{ ...run.visits[0], status: "gated" }];
  await expect(activity.getByText("Waiting for a gate answer")).toBeVisible();
  await expect(activity.getByText("Scoring is in progress.")).toBeVisible();
  await expect(page.getByRole("region", { name: "Gate assess/approve" })).toBeVisible();

  run = activityRun([previous, finished, scorer], { status: "done" });
  await expect(activity.getByText("Run completed")).toBeVisible();
  await expect(activity.getByText("Scoring is in progress.")).toBeVisible();
  await expect(log).toContainText("Intake fixture log");

  run = activityRun([previous, finished, { ...scorer, status: "finished" }], { status: "done" });
  await expect(activity.getByText("Scoring is in progress.")).toBeHidden();
});

test("factory and fleet Runs use the scoped queue and retain status when activity is unavailable", async ({ page }) => {
  await mockActivityApi(page);
  const fallback = { ...activitySummary, id: "run_without_activity" };
  const queued: Schemas["QueuedSession"] = {
    id: activitySession.id,
    factory: activitySummary.factory,
    run: activitySummary.id,
    kind: "stage",
    endpoint: "linux",
    status: "ready",
    attempt: 0,
    stage: "assess",
    createdAt: activityAt,
    waitSeconds: 42,
  };
  await page.route("**/factories/default/runs", (route) => route.fulfill({ json: { runs: [activitySummary, fallback] } }));
  await page.route("**/factories/default/tree", (route) => route.fulfill({ json: {} }));
  await page.route("**/factories/default/sessions", (route) =>
    route.fulfill({ json: { sessions: [queued, { ...queued, id: "ses_other_factory", factory: "payments", run: fallback.id }] } }),
  );
  await page.route("**/fleet/runs?*", (route) => route.fulfill({ json: { runs: [activitySummary, fallback] } }));
  await page.route(/\/fleet\/sessions(?:\?|$)/, (route) => {
    const factory = new URL(route.request().url()).searchParams.get("factory");
    return factory === "default"
      ? route.fulfill({ status: 503, json: { detail: "Queue temporarily unavailable" } })
      : route.fulfill({ json: { sessions: [queued] } });
  });

  await openActivityPage(page, "#/factories/default/runs");
  const table = page.getByRole("table", { name: "Runs" });
  const waitingRow = table.getByRole("row").filter({ has: page.getByRole("link", { name: activitySummary.id, exact: true }) });
  const fallbackRow = table.getByRole("row").filter({ has: page.getByRole("link", { name: fallback.id, exact: true }) });
  await expect(waitingRow).toContainText("Waiting for a runner");
  await expect(fallbackRow.getByText("running", { exact: true })).toBeVisible();
  await expect(fallbackRow).not.toContainText("Waiting for a runner");

  await go(page, "#/runs");
  const filter = page.getByRole("combobox", { name: "Factory" });
  await expect(filter).toBeVisible();
  await expect(waitingRow).toContainText("Waiting for a runner");
  const scopedRequest = page.waitForResponse((response) => {
    const url = new URL(response.url());
    return url.pathname === "/fleet/sessions" && url.searchParams.get("factory") === "default";
  });
  await filter.selectOption({ label: "default" });
  expect((await scopedRequest).status()).toBe(503);
  await expect(waitingRow.getByText("running", { exact: true })).toBeVisible();
  await expect(waitingRow).not.toContainText("Waiting for a runner");
});


test("Add factory creates a managed directory and Setup writes the predefined host files", async ({ page }) => {
  await signIn(page, "/console/#/factories", "Factories");
  await page.getByLabel("Factory id", { exact: true }).fill("planning-starter");
  await expect(page.getByLabel("Directory on the server")).toHaveCount(0);
  await page.getByRole("button", { name: "Add factory", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Setup", exact: true })).toBeVisible();

  const path = join(e2eState().root, "factories", "planning-starter");
  expect(existsSync(path)).toBe(true);
  await page.getByLabel("Factory name").fill("Planning starter");
  await page.getByRole("button", { name: "Create the factory", exact: true }).click();
  await expect(page.getByRole("tab", { name: "Form" })).toBeVisible();

  const factory = parse(readFileSync(join(path, "factory.yaml"), "utf8"));
  expect(factory.name).toBe("Planning starter");
  expect(factory.workerDefaults.runner).toBeUndefined();
  expect(factory.repositories).toEqual([]);
  expect(factory["x-forge"]).toBeUndefined();
  expect(existsSync(join(path, "stages/plan.md"))).toBe(true);
  expect(existsSync(join(path, "workers/planner/worker.md"))).toBe(true);

  await go(page, "#/factories/planning-starter");
  await expect(page.getByRole("region", { name: "Factory files" })).toContainText(path);
  await page.getByRole("link", { name: "Edit repositories", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Repositories", exact: true })).toBeVisible();
  const help = page.getByRole("button", { name: "Help for Repositories", exact: true });
  await help.hover();
  const helpPanel = page.getByRole("group", { name: "Repositories help", exact: true });
  await expect(helpPanel).toContainText("Repositories in the Factory's scope.");
  await expect(helpPanel.locator("code")).toHaveText("/repositories");
  const doc = helpPanel.getByRole("link", { name: "Adding a repository to the factory" });
  const docsTabPromise = page.waitForEvent("popup");
  await doc.click();
  const docsTab = await docsTabPromise;
  await expect(docsTab.getByRole("heading", { name: "Add a repository to an existing factory" })).toBeVisible();
  await docsTab.close();

  await page.getByRole("button", { name: "Add repository host", exact: true }).click();
  await page.getByRole("combobox", { name: "Repository host 1 *", exact: true }).press("ArrowDown");
  await page.getByRole("option", { name: "github", exact: true }).click();
  await page.getByRole("button", { name: "Add repository host", exact: true }).click();
  const customHost = page.getByRole("combobox", { name: "Repository host 2 *", exact: true });
  await customHost.fill("git.example.test");
  await customHost.press("Tab");
  await expect(customHost).toHaveValue("git.example.test");

  await page.route("**/code-hosts", (route) => route.fulfill({ json: { hosts: [] } }));
  await page.route("**/factories/planning-starter/repository-search?*", (route) => {
    expect(new URL(route.request().url()).searchParams.get("discover")).toBe("true");
    return route.fulfill({ json: {
      host: "github.com", kind: "github", credential: "token", notes: [],
      repositories: [{ host: "github.com", owner: "acme", name: "widgets", allowed: false, reason: "Unlisted" }],
    } });
  });
  await page.getByRole("button", { name: "Choose repository", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Choose repository" });
  await picker.getByRole("button", { name: /acme\/widgets/ }).click();
  await expect(page.getByLabel("Repository owner *", { exact: true })).toHaveValue("acme");
  await expect(page.getByLabel("Repository owner *", { exact: true })).toHaveAttribute("name", "/repositories/0/owner");
  await expect(page.getByLabel("Repository name *", { exact: true })).toHaveValue("widgets");
  await page.getByRole("button", { name: "Choose repository", exact: true }).click();
  await picker.getByRole("button", { name: /acme\/widgets/ }).click();
  await expect(page.getByText("acme/widgets is already in the list.")).toBeVisible();
  await expect(page.getByLabel("Repository owner *", { exact: true })).toHaveCount(1);
  expect(parse(readFileSync(join(path, "factory.yaml"), "utf8"))).toEqual(factory);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Saved factory.yaml", { exact: false })).toBeVisible();
  const edited = parse(readFileSync(join(path, "factory.yaml"), "utf8"));
  expect(edited).toEqual({
    ...factory,
    codeForges: ["github", "git.example.test"],
    repositories: [{ owner: "acme", name: "widgets", codeForge: "github" }],
  });

  await page.getByRole("link", { name: "All factory fields" }).click();
  await page.getByRole("link", { name: "Blueprint fields", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Blueprint fields", exact: true })).toBeVisible();
  const firstStage = page.getByRole("combobox", { name: "First stage *", exact: true }).first();
  await expect(firstStage).toHaveValue("plan");
  await expect(firstStage.getByRole("option", { name: "end", exact: true })).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Prompt instructions format", exact: true })).toHaveValue("1");
  await expect(page.getByLabel("Prompt file path *", { exact: true })).toHaveValue("stages/plan.md");
});
