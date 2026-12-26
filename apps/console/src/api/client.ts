// The typed client for the Forge API. Types come from src/api/forge.d.ts, which
// scripts/gen-api.mjs generates from openapi/forge.openapi.yaml.
import createClient, { type Middleware } from "openapi-fetch";
import type { components, paths } from "./forge";

export type Schemas = components["schemas"];
export type Client = ReturnType<typeof createClient<paths>>;
export type Problem = Schemas["Problem"];

/** A client that sends `token` as the bearer credential to `baseUrl`, this page's own forge by
 * default or a linked forge. The token lives only in memory and goes only to that forge. */
export function client(token: string | null, baseUrl?: string): Client {
  const c = createClient<paths>({ baseUrl: baseUrl ?? window.location.origin });
  if (token === null) return c;
  const auth: Middleware = {
    onRequest({ request }) {
      request.headers.set("Authorization", `Bearer ${token}`);
      return request;
    },
  };
  c.use(auth);
  return c;
}

/** The text of a problem, or a fallback. */
export function describe(error: unknown, fallback = "The request failed."): string {
  if (error && typeof error === "object" && "detail" in error && typeof (error as Problem).detail === "string") {
    return (error as Problem).detail as string;
  }
  if (error instanceof Error) return error.message;
  return fallback;
}

export type PutResult =
  | { ok: true; written: Schemas["FactoryResourceWritten"] }
  | { ok: false; status: number; problem: Problem };

/** `putFactoryResource`: replaces a file whose `etag` the editor loaded, or creates a new one. The
 * client percent-encodes the `/` in `resource`, as the operation expects. */
export async function putResource(
  api: Client,
  factory: string,
  resource: string,
  content: string,
  etag: string | null,
): Promise<PutResult> {
  const header = etag === null ? { "If-None-Match": "*" as const } : { "If-Match": etag };
  const res = await api.PUT("/factories/{factory}/tree/{resource}", {
    params: { path: { factory, resource }, header },
    body: { content },
  });
  const status = res.response.status;
  if (res.data) return { ok: true, written: res.data };
  const problem = (res.error as Problem | undefined) ?? { type: "about:blank", title: "", status };
  return { ok: false, status, problem };
}
