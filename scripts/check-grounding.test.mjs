import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import assert from "node:assert/strict";
import { evaluateGrounding } from "./check-grounding.mjs";

function fixture(t) {
  const repo = mkdtempSync(join(tmpdir(), "forge-grounding-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  function git(...args) {
    return execFileSync("git", ["-C", repo, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test", ...args], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  }

  git("init", "-q");
  mkdirSync(join(repo, "src"));
  const path = "src/lib.rs";
  writeFileSync(join(repo, path), "pub fn known() {}\npub fn unavailable_suffix() {}\n");
  symlinkSync("lib.rs", join(repo, "src/link.rs"));
  git("add", "src");
  git("commit", "-qm", "Pin the grounding fixture");
  const revision = git("rev-parse", "HEAD");
  writeFileSync(join(repo, path), "pub fn unavailable() {}\n");
  git("add", "src");
  git("commit", "-qm", "Change the committed source after the pin");
  git("replace", revision, git("rev-parse", "HEAD"));
  writeFileSync(join(repo, path), "pub fn worktree_only() {}\n");

  const known = { path, symbol: "known" };
  const absent = { path, symbol: "unavailable" };
  const manifest = {
    tasks: [
      { id: "lookup", revision, intent: "Locate known in src/lib.rs.", expect: "present", probe: known },
      { id: "absence", revision, intent: "Check whether unavailable is an identifier in src/lib.rs.", expect: "absent", probe: absent },
    ],
  };
  const completed = (answer, tokens, claims = []) => ({ status: "completed", answer, tokens, claims });
  function results(lookupAttempts, absenceAttempts) {
    return {
      model: "fixture-model",
      harness: "codex",
      budget: 4096,
      trials: [lookupAttempts, absenceAttempts].flatMap((attempts, i) => {
        if (!attempts) return [];
        const { id: task, revision, intent } = manifest.tasks[i];
        return [{ task, revision, intent, attempts }];
      }),
    };
  }
  return { repo, manifest, results, completed, known, absent };
}

test("scores paired claims at the exact pin and counts retries and failed attempts", (t) => {
  const { repo, manifest, results, completed, known, absent } = fixture(t);
  const baseline = results([
    { status: "failed", tokens: 50, claims: [absent] },
    completed("present", 100, [known, { path: "src/lib.rs", symbol: "worktree_only" }]),
  ], [completed("absent", 60)]);
  const candidate = results([completed("present", 35, [known])], [completed("absent", 25)]);
  const report = evaluateGrounding(repo, manifest, baseline, candidate);
  assert.equal(report.taskCount, 2);
  assert.equal(report.baseline.retries, 1);
  assert.equal(report.baseline.failedAttempts, 1);
  assert.equal(report.baseline.reportedTokens, 210);
  assert.equal(report.baseline.unsupportedClaims, 2);
  assert.deepEqual(report.baseline.details[0].unsupported, [
    { attempt: 1, ...absent, evidence: "absent" },
    { attempt: 2, path: "src/lib.rs", symbol: "worktree_only", evidence: "absent" },
  ]);
  assert.equal(report.candidate.reportedTokens, 60);
  assert.equal(report.candidate.tasksCorrect, 2);
  assert.equal(report.candidate.unsupportedClaims, 0);
  assert.equal(report.fewerTokensWithoutCorrectnessRegression, true);
});

test("keeps missing and failed final results in the sample and withholds token reduction", (t) => {
  const { repo, manifest, results, completed, known } = fixture(t);
  const baseline = results([completed("present", 100, [known])], [completed("absent", 100)]);
  const candidate = results([completed("present", 10, [known]), { status: "failed", tokens: null }]);
  const report = evaluateGrounding(repo, manifest, baseline, candidate);
  assert.equal(report.candidate.tasksCorrect, 0);
  assert.equal(report.candidate.missingTrials, 1);
  assert.equal(report.candidate.unreportedTokenAttempts, 1);
  assert.deepEqual(report.regressedTasks, ["lookup", "absence"]);
  assert.deepEqual(report.candidate.details.map((task) => task.finalStatus), ["failed", "missing"]);
  assert.equal(report.fewerTokensWithoutCorrectnessRegression, false);
});

test("counts unresolved claims without following symlinks or accepting an uncited lookup", (t) => {
  const { repo, manifest, results, completed, known } = fixture(t);
  const baseline = results([completed("present", 100, [known])], [completed("absent", 100)]);
  const candidate = results(
    [completed("present", 10, [{ path: "src/link.rs", symbol: "known" }, { path: "missing.txt", symbol: "known" }])],
    [completed("absent", 10)],
  );
  const report = evaluateGrounding(repo, manifest, baseline, candidate);
  assert.equal(report.candidate.unsupportedClaims, 2);
  assert.deepEqual(report.candidate.details[0].unsupported.map(({ evidence }) => evidence), ["unverified", "absent"]);
  assert.deepEqual(report.regressedTasks, ["lookup"]);
  assert.equal(report.fewerTokensWithoutCorrectnessRegression, false);
});

test("rejects mismatched trial inputs, mutable revisions, and probes contradicted by the pin", (t) => {
  const { repo, manifest, results, completed, known } = fixture(t);
  const baseline = results([completed("present", 100, [known])], [completed("absent", 100)]);
  assert.throws(() => evaluateGrounding(repo, manifest, baseline, { ...baseline, budget: 2048 }), /same model, harness, and token budget/);
  const changedIntent = structuredClone(baseline);
  changedIntent.trials[0].intent += " Please.";
  assert.throws(() => evaluateGrounding(repo, manifest, baseline, changedIntent), /match the manifest revision and intent/);
  const changedRevision = structuredClone(manifest);
  changedRevision.tasks[0].revision = "HEAD";
  assert.throws(() => evaluateGrounding(repo, changedRevision, baseline, baseline), /full lowercase commit hashes/);
  const invalidProbe = structuredClone(manifest);
  invalidProbe.tasks[1].probe = known;
  assert.throws(() => evaluateGrounding(repo, invalidProbe, baseline, baseline), /does not agree with the manifest/);
  const invalidPath = structuredClone(baseline);
  invalidPath.trials[0].attempts[0].claims = [{ path: "src/../outside", symbol: "known" }];
  assert.throws(() => evaluateGrounding(repo, manifest, baseline, invalidPath), /relative to the repository root/);
});

test("accepts JSON files through the CLI", (t) => {
  const { repo, manifest, results, completed, known } = fixture(t);
  const before = results([completed("present", 100, [known])], [completed("absent", 100)]);
  const after = results([completed("present", 10, [known])], [completed("absent", 10)]);
  const files = [manifest, before, after].map((data, i) => {
    const file = join(repo, `${i}.json`);
    writeFileSync(file, JSON.stringify(data));
    return file;
  });
  const script = fileURLToPath(new URL("./check-grounding.mjs", import.meta.url));
  const report = JSON.parse(execFileSync(process.execPath, [script, repo, ...files], { encoding: "utf8" }));
  assert.equal(report.taskCount, 2);
  assert.equal(report.fewerTokensWithoutCorrectnessRegression, true);
});
