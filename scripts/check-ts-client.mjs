// Checks that the TypeScript generator accepts the OpenAPI document: openapi-typescript writes
// the types, and tsc compiles them with a probe that names every operationId.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import openapiTS, { astToString } from "openapi-typescript";

const root = resolve(fileURLToPath(import.meta.url), "../..");
const spec = join(root, "openapi/forge.openapi.yaml");
const dir = mkdtempSync(join(tmpdir(), "forge-ts-client-"));

try {
  const ast = await openapiTS(new URL(`file://${spec}`));
  writeFileSync(join(dir, "forge.d.ts"), astToString(ast));

  // Every operationId must be a key of `operations`; a missing one fails to compile.
  const ids = [...readFileSync(spec, "utf8").matchAll(/^\s+operationId:\s*(\S+)\s*$/gm)].map((m) => m[1]);
  if (ids.length === 0) throw new Error("no operationIds found");
  const probe = [
    'import type { operations, paths } from "./forge";',
    "type Op = keyof operations;",
    ...ids.map((id, i) => `const op${i}: Op = ${JSON.stringify(id)};`),
    'type Report = paths["/factories/{factory}/validate"]["post"]["responses"][200]["content"]["application/json"];',
    "const valid: Report[\"valid\"] = true;",
    `export const all = [${ids.map((_, i) => `op${i}`).join(", ")}, valid];`,
    "",
  ].join("\n");
  writeFileSync(join(dir, "probe.ts"), probe);

  const tsc = join(root, "node_modules/typescript/bin/tsc");
  execFileSync(
    process.execPath,
    [tsc, "--noEmit", "--strict", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "--skipLibCheck", "false", join(dir, "probe.ts")],
    { stdio: "inherit" },
  );
  console.log(`TypeScript client: ${ids.length} operations compile`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
