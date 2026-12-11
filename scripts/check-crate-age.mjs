// Fails when Cargo.lock holds a crates.io version published less than MIN_AGE_HOURS ago
// (default 12), the Cargo counterpart of pnpm's minimumReleaseAge.
//
// Cargo has no stable minimum-age setting yet, so this reads each locked version's `pubtime`
// from the crates.io sparse index. Versions published before the index recorded `pubtime` count
// as old. CI builds with --locked, so the lockfile is what gets installed.
//
// Usage: node scripts/check-crate-age.mjs [path/to/Cargo.lock]

import { readFileSync } from "node:fs";

const lockPath = process.argv[2] ?? new URL("../Cargo.lock", import.meta.url).pathname;
const minAgeHours = Number(process.env.MIN_AGE_HOURS ?? 12);
const cutoff = Date.now() - minAgeHours * 3600 * 1000;
const CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index";

const packages = [];
for (const block of readFileSync(lockPath, "utf8").split(/\n\[\[package\]\]\n/).slice(1)) {
  const field = (k) => block.match(new RegExp(`^${k} = "([^"]*)"`, "m"))?.[1];
  if (field("source") === CRATES_IO) packages.push({ name: field("name"), version: field("version") });
}

function indexPath(name) {
  const n = name.toLowerCase();
  if (n.length <= 2) return `${n.length}/${n}`;
  if (n.length === 3) return `3/${n[0]}/${n}`;
  return `${n.slice(0, 2)}/${n.slice(2, 4)}/${n}`;
}

const entries = new Map();
async function versions(name) {
  if (!entries.has(name)) {
    entries.set(
      name,
      (async () => {
        const res = await fetch(`https://index.crates.io/${indexPath(name)}`);
        if (!res.ok) throw new Error(`${name}: index answered ${res.status}`);
        const text = await res.text();
        return new Map(
          text
            .split("\n")
            .filter(Boolean)
            .map((line) => JSON.parse(line))
            .map((v) => [v.vers, v.pubtime]),
        );
      })(),
    );
  }
  return entries.get(name);
}

const tooNew = [];
const queue = [...packages];
await Promise.all(
  Array.from({ length: 16 }, async () => {
    for (let p = queue.shift(); p; p = queue.shift()) {
      const all = await versions(p.name);
      if (!all.has(p.version)) throw new Error(`${p.name} ${p.version} is not in the crates.io index`);
      const pubtime = all.get(p.version);
      if (pubtime && Date.parse(pubtime) > cutoff) tooNew.push(`${p.name} ${p.version} (published ${pubtime})`);
    }
  }),
);

if (tooNew.length) {
  console.error(`Cargo.lock has crates published less than ${minAgeHours} hours ago:`);
  for (const line of tooNew.sort()) console.error(`  ${line}`);
  console.error("Pin an older version (cargo update -p <crate> --precise <version>) or wait.");
  process.exit(1);
}
console.log(`Cargo.lock: ${packages.length} crates, all published more than ${minAgeHours} hours ago`);
