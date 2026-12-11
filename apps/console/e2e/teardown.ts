import { rmSync } from "node:fs";
import { e2eState } from "./env";

export default async function teardown() {
  const s = e2eState();
  for (const pid of s.pids) {
    try {
      process.kill(pid, "SIGINT");
    } catch {}
  }
  await new Promise((r) => setTimeout(r, 1000));
  for (const pid of s.pids) {
    try {
      process.kill(pid, "SIGKILL");
    } catch {}
  }
  if (!process.env.FORGE_E2E_KEEP) rmSync(s.root, { recursive: true, force: true });
}
