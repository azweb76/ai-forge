// Copies the Swagger UI files that `forge serve` embeds from the pinned `swagger-ui-dist`
// devDependency into crates/forge-core/assets/swagger-ui. With --check, fails when the
// committed copy differs from the package, so the version in package.json is the one served.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkgDir = dirname(require.resolve("swagger-ui-dist/package.json"));
const version = JSON.parse(readFileSync(join(pkgDir, "package.json"), "utf8")).version;
const out = join(root, "crates/forge-core/assets/swagger-ui");
const files = [
  "swagger-ui-bundle.js",
  "swagger-ui-bundle.js.LICENSE.txt",
  "swagger-ui.css",
  "favicon-32x32.png",
  "LICENSE",
  "NOTICE",
];
const check = process.argv.includes("--check");
let stale = [];
mkdirSync(out, { recursive: true });
for (const name of files) {
  const want = readFileSync(join(pkgDir, name));
  if (check) {
    let have;
    try {
      have = readFileSync(join(out, name));
    } catch {
      have = Buffer.alloc(0);
    }
    if (!want.equals(have)) stale.push(name);
  } else {
    writeFileSync(join(out, name), want);
  }
}
const versionFile = join(out, "VERSION");
if (check) {
  let have = "";
  try {
    have = readFileSync(versionFile, "utf8").trim();
  } catch {}
  if (have !== version) stale.push("VERSION");
  if (stale.length) {
    console.error(`assets/swagger-ui differs from swagger-ui-dist ${version}: ${stale.join(", ")}`);
    console.error("run `pnpm vendor:swagger-ui` and commit the result");
    process.exit(1);
  }
  console.log(`assets/swagger-ui matches swagger-ui-dist ${version}`);
} else {
  writeFileSync(versionFile, version + "\n");
  console.log(`copied swagger-ui-dist ${version} to ${out}`);
}
