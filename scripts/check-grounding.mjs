#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { devNull } from "node:os";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const identifier = /^[\p{ID_Start}_$][\p{ID_Continue}$]*$/u;

function requireInput(condition, message) {
  if (!condition) throw new Error(message);
}

function text(value) {
  return typeof value === "string" && value.trim().length > 0;
}

function validateClaim(claim) {
  const { path, symbol } = claim ?? {};
  requireInput(
    text(path) && !/[:\\\p{Cc}]/u.test(path) &&
      path.split("/").every((part) => part && part !== "." && part !== ".." && part !== ".git"),
    "Probe and claim paths must name a file relative to the repository root.",
  );
  requireInput(typeof symbol === "string" && identifier.test(symbol), "Probe and claim symbols must be identifiers.");
}

function readPinnedObjects(repository) {
  const env = {
    PATH: process.env.PATH,
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: devNull,
    GIT_NO_LAZY_FETCH: "1",
    GIT_ALLOW_PROTOCOL: "",
    GIT_TERMINAL_PROMPT: "0",
  };
  function git(...args) {
    try {
      return execFileSync("git", ["--no-replace-objects", "--literal-pathspecs", "-C", resolve(repository), ...args], {
        env,
        maxBuffer: 4 * 1024 * 1024,
        timeout: 10_000,
        stdio: ["ignore", "pipe", "pipe"],
      });
    } catch {
      throw new Error(`Could not read pinned Git objects with ${args[0]}.`);
    }
  }

  function readIdentifiers(revision, path) {
    try {
      const treeEntry = git("ls-tree", "--full-tree", "-z", revision, "--", path).toString("utf8");
      if (!treeEntry) return new Set();
      const entry = /^100(?:644|755) blob ([0-9a-f]+)\t([^\0]+)\0$/u.exec(treeEntry);
      if (!entry || entry[2] !== path) return null;
      const blob = git("cat-file", "blob", entry[1]);
      const source = new TextDecoder("utf-8", { fatal: true }).decode(blob);
      return source.includes("\0") ? null : new Set(source.match(/[\p{ID_Continue}$]+/gu) ?? []);
    } catch {
      return null;
    }
  }

  const revisions = new Set();
  const identifiersByFile = new Map();
  return {
    requireCommit(revision) {
      if (revisions.has(revision)) return;
      const resolved = git("rev-parse", "--verify", `${revision}^{commit}`).toString("utf8").trim();
      requireInput(resolved === revision, "Task revisions must be full hashes identifying commits.");
      revisions.add(revision);
    },
    findSymbol(revision, { path, symbol }) {
      const key = `${revision}:${path}`;
      if (!identifiersByFile.has(key)) identifiersByFile.set(key, readIdentifiers(revision, path));
      const identifiers = identifiersByFile.get(key);
      if (identifiers === null) return "unverified";
      return identifiers.has(symbol) ? "present" : "absent";
    },
  };
}

function validateTasks(manifest) {
  requireInput(Array.isArray(manifest?.tasks), "The manifest must list tasks.");
  const tasks = new Map();
  for (const task of manifest.tasks) {
    requireInput(text(task?.id) && !tasks.has(task.id), "Task IDs must be unique non-empty strings.");
    requireInput(
      typeof task.revision === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(task.revision),
      "Task revisions must be full lowercase commit hashes.",
    );
    requireInput(text(task.intent), "Each task must have an intent.");
    requireInput(task.expect === "present" || task.expect === "absent", "Expected answers must be present or absent.");
    validateClaim(task.probe);
    tasks.set(task.id, task);
  }
  const expectations = new Set(manifest.tasks.map((task) => task.expect));
  requireInput(expectations.size === 2, "Include at least one present and one absent task.");
  return tasks;
}

function validateResults(results, tasks) {
  requireInput(text(results?.model) && text(results?.harness), "Results must name the model and harness.");
  requireInput(Number.isSafeInteger(results.budget) && results.budget > 0, "Results must include a positive integer token budget.");
  requireInput(Array.isArray(results.trials), "Results must include a trials array.");
  const trials = new Map();
  for (const trial of results.trials) {
    const task = tasks.get(trial?.task);
    requireInput(task && !trials.has(task.id), "Each trial must name a unique task from the manifest.");
    requireInput(trial.revision === task.revision && trial.intent === task.intent, `Trial ${task.id} must match the manifest revision and intent.`);
    requireInput(Array.isArray(trial.attempts), "Trial attempts must be an array.");
    for (const attempt of trial.attempts) {
      requireInput(attempt?.status === "completed" || attempt?.status === "failed", "Attempt status must be completed or failed.");
      requireInput(
        attempt.tokens === null || (Number.isSafeInteger(attempt.tokens) && attempt.tokens >= 0),
        "Attempt tokens must be a nonnegative integer or null when unreported.",
      );
      if (attempt.status === "completed") {
        requireInput(attempt.answer === "present" || attempt.answer === "absent", "A completed attempt must answer present or absent.");
        requireInput(Array.isArray(attempt.claims), "A completed attempt must list its claims.");
      }
      if (attempt.claims !== undefined) {
        requireInput(Array.isArray(attempt.claims), "Claims must be an array.");
        for (const claim of attempt.claims) validateClaim(claim);
      }
    }
    trials.set(task.id, trial.attempts);
  }
  return trials;
}

function score(tasks, trials, objects) {
  const totals = {
    tasksCorrect: 0,
    missingTrials: 0,
    attempts: 0,
    failedAttempts: 0,
    retries: 0,
    unsupportedClaims: 0,
    reportedTokens: 0,
    unreportedTokenAttempts: 0,
  };
  const details = [];
  for (const task of tasks.values()) {
    const attempts = trials.get(task.id) ?? [];
    const unsupported = [];
    totals.attempts += attempts.length;
    totals.retries += Math.max(attempts.length - 1, 0);
    totals.missingTrials += Number(attempts.length === 0);

    for (const [index, attempt] of attempts.entries()) {
      totals.failedAttempts += Number(attempt.status === "failed");
      totals.reportedTokens += attempt.tokens ?? 0;
      totals.unreportedTokenAttempts += Number(attempt.tokens === null);
      for (const { path, symbol } of attempt.claims ?? []) {
        const evidence = objects.findSymbol(task.revision, { path, symbol });
        if (evidence !== "present") unsupported.push({ attempt: index + 1, path, symbol, evidence });
      }
    }

    const last = attempts.at(-1);
    const citesProbe = last?.claims?.some(({ path, symbol }) => path === task.probe.path && symbol === task.probe.symbol);
    const correct = last?.status === "completed" && last.answer === task.expect && (task.expect === "absent" || citesProbe === true);
    totals.tasksCorrect += Number(correct);
    totals.unsupportedClaims += unsupported.length;
    details.push({
      task: task.id,
      revision: task.revision,
      expected: task.expect,
      correct,
      finalStatus: last?.status ?? "missing",
      answer: last?.answer ?? null,
      unsupported,
    });
  }
  requireInput(Number.isSafeInteger(totals.reportedTokens), "The reported token total exceeds the safe integer range.");
  return { ...totals, details };
}

/** Compare supplied trial results against file and identifier probes in local commit trees. */
export function evaluateGrounding(repository, manifest, baselineInput, candidateInput) {
  const tasks = validateTasks(manifest);
  const baselineTrials = validateResults(baselineInput, tasks);
  const candidateTrials = validateResults(candidateInput, tasks);
  const { model, harness, budget } = baselineInput;
  requireInput(
    model === candidateInput.model && harness === candidateInput.harness && budget === candidateInput.budget,
    "Baseline and candidate must use the same model, harness, and token budget.",
  );

  const objects = readPinnedObjects(repository);
  for (const task of tasks.values()) {
    objects.requireCommit(task.revision);
    requireInput(
      objects.findSymbol(task.revision, task.probe) === task.expect,
      `The pinned source does not agree with the manifest for task ${task.id}.`,
    );
  }
  const baseline = score(tasks, baselineTrials, objects);
  const candidate = score(tasks, candidateTrials, objects);
  const regressedTasks = baseline.details.filter((task, i) => task.correct && !candidate.details[i].correct).map((task) => task.task);
  const fewerTokensWithoutCorrectnessRegression =
    candidate.reportedTokens < baseline.reportedTokens &&
    baseline.unreportedTokenAttempts === 0 && candidate.unreportedTokenAttempts === 0 &&
    baseline.missingTrials === 0 && candidate.missingTrials === 0 &&
    candidate.tasksCorrect > 0 && regressedTasks.length === 0 &&
    candidate.failedAttempts <= baseline.failedAttempts && candidate.unsupportedClaims <= baseline.unsupportedClaims;

  return {
    method: "Offline evaluation of supplied results against lexical file and identifier evidence. Behavioral truth and trial provenance are unverified.",
    model,
    harness,
    budget,
    taskCount: tasks.size,
    baseline,
    candidate,
    regressedTasks,
    fewerTokensWithoutCorrectnessRegression,
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    requireInput(process.argv.length === 6, "Usage: node scripts/check-grounding.mjs <repo> <tasks.json> <baseline.json> <candidate.json>");
    const [, , repository, ...files] = process.argv;
    const [manifest, baseline, candidate] = files.map((file) => JSON.parse(readFileSync(file, "utf8")));
    console.log(JSON.stringify(evaluateGrounding(repository, manifest, baseline, candidate), null, 2));
  } catch (error) {
    console.error(JSON.stringify({ error: error.message }));
    process.exitCode = 1;
  }
}
