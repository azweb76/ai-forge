// Shared between the global setup, the tests and the teardown.
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const here = dirname(fileURLToPath(import.meta.url));
export const repoRoot = resolve(here, "../../..");
export const stateFile = join(here, "../.e2e-state.json");

export type E2EState = {
  api: string;
  token: string;
  runner: string;
  factory: string;
  pids: number[];
  root: string;
};

export function e2eState(): E2EState {
  return JSON.parse(readFileSync(stateFile, "utf8")) as E2EState;
}

/** Calls the API with the operator token. */
export async function api<T = unknown>(path: string, init: RequestInit = {}): Promise<{ status: number; body: T; etag: string | null }> {
  const s = e2eState();
  const headers = new Headers(init.headers);
  headers.set("Authorization", `Bearer ${s.token}`);
  if (init.body) headers.set("Content-Type", "application/json");
  const resp = await fetch(`${s.api}${path}`, { ...init, headers });
  const text = await resp.text();
  return { status: resp.status, body: (text ? JSON.parse(text) : null) as T, etag: resp.headers.get("ETag") };
}
