// Writes src/api/forge.d.ts from openapi/forge.openapi.yaml. With --check, fails when the committed
// file is out of date, so the console's types always match the API document.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import openapiTS, { astToString } from "openapi-typescript";

const here = dirname(fileURLToPath(import.meta.url));
const spec = resolve(here, "../../../openapi/forge.openapi.yaml");
const out = join(here, "../src/api/forge.d.ts");
const header = "// Generated from openapi/forge.openapi.yaml by scripts/gen-api.mjs. Do not edit.\n\n";
const text = header + astToString(await openapiTS(new URL(`file://${spec}`)));

if (process.argv.includes("--check")) {
  let current = "";
  try {
    current = readFileSync(out, "utf8");
  } catch {}
  if (current !== text) {
    console.error("apps/console/src/api/forge.d.ts is out of date; run `pnpm --filter @forge/console gen:api`");
    process.exit(1);
  }
  console.log("console API types match openapi/forge.openapi.yaml");
} else {
  writeFileSync(out, text);
  console.log(`wrote ${out}`);
}
