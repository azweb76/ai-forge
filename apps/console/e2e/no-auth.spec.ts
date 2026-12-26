import { expect, test } from "@playwright/test";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { join } from "node:path";
import { e2eState, repoRoot } from "./env";

test("a fresh console can administer a loopback forge without a token", async ({ page, request }) => {
  const socket = createServer();
  await new Promise<void>((resolve, reject) => {
    socket.once("error", reject);
    socket.listen(0, "127.0.0.1", resolve);
  });
  const address = socket.address();
  if (!address || typeof address === "string") throw new Error("Expected a TCP address");
  await new Promise<void>((resolve) => socket.close(() => resolve()));
  const listen = `127.0.0.1:${address.port}`;
  const api = `http://${listen}`;
  const forge = spawn(process.env.FORGE_BIN ?? join(repoRoot, "target/debug/forge"), ["serve", "--no-auth", "--local-runners", "off"], {
    env: {
      ...process.env,
      FORGE_LISTEN: listen,
      FORGE_API: api,
      FORGE_DB: join(e2eState().root, "no-auth.sqlite"),
      FORGE_FACTORY: join(repoRoot, "crates/forge-core/tests/fixtures/valid/minimal"),
      FORGE_CONSOLE_DIR: process.env.FORGE_CONSOLE_DIR ?? join(repoRoot, "apps/console/out"),
    },
    stdio: "inherit",
  });
  const closed = once(forge, "close");
  try {
    await expect.poll(async () => {
      const response = await request.get(`${api}/openapi.json`).catch(() => null);
      return response?.status();
    }).toBe(200);

    await page.goto(`${api}/console/`);
    await expect(page.getByRole("heading", { name: "Fleet", exact: true })).toBeVisible();
    await expect(page.getByLabel("Operator token")).toHaveCount(0);
    await page.getByRole("navigation", { name: "Sections" }).getByRole("link", { name: "Access" }).click();
    const operators = page.getByRole("region", { name: "Operator tokens" });
    await expect(operators.getByRole("table")).toBeVisible();
    await page.reload();
    await expect(operators.getByRole("table")).toBeVisible();
    await operators.getByRole("checkbox", { name: "default" }).check();
    await operators.getByRole("button", { name: "Create operator token" }).click();
    await expect(operators.getByLabel("New token")).toContainText("forge_op_");
  } finally {
    forge.kill();
    await closed;
  }
});
