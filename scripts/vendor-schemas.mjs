// Vendors the Open Factory Spec JSON Schemas at a pinned commit into schemas/.
//
// The upstream schemas use relative `$ref`s and declare no `$id`, so each vendored copy gets an
// `$id` under the pinned raw URL. Validators then resolve every `$ref` offline.
//
// Usage: node scripts/vendor-schemas.mjs [commit]

import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

const REPO = "warpdotdev/open-factory-spec";
const COMMIT = process.argv[2] ?? "a2e08ab586c0c962b19a74cec89781c8bd6f88fa";
const FILES = [
  "common.schema.json",
  "factory.schema.json",
  "worker.schema.json",
  "automation.schema.json",
  "runner.schema.json",
  "webhook.schema.json",
  "scorer.schema.json",
  "benchmark-suite.schema.json",
  "benchmark-task.schema.json",
];

const base = `https://raw.githubusercontent.com/${REPO}/${COMMIT}`;
const out = new URL("../schemas/", import.meta.url).pathname;
await mkdir(out, { recursive: true });

for (const name of FILES) {
  const res = await fetch(`${base}/schemas/${name}`);
  if (!res.ok) throw new Error(`${name}: HTTP ${res.status}`);
  const schema = await res.json();
  if (schema.$id) throw new Error(`${name} already declares $id; revisit this script`);
  const withId = { $schema: schema.$schema, $id: `${base}/schemas/${name}`, ...schema };
  await writeFile(join(out, name), JSON.stringify(withId, null, 2) + "\n");
  console.log(`vendored ${name}`);
}

const license = await fetch(`${base}/LICENSE`);
if (!license.ok) throw new Error(`LICENSE: HTTP ${license.status}`);
await writeFile(join(out, "LICENSE"), await license.text());
console.log(`pinned ${REPO}@${COMMIT}`);
