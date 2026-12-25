import type { Schemas } from "@/api/client";
import type { Path } from "./SchemaForm";
import type { SchemaNode } from "./schemaFields";
import { BUILTIN_CODE_HOSTS, hostForCodeForge } from "./codeHosts";

export type FieldChoices = { values: string[]; custom?: boolean };
export type ChoicesFor = (path: Path, node: SchemaNode) => FieldChoices | undefined;

const object = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : {};
const array = (value: unknown): unknown[] => Array.isArray(value) ? value : [];
const strings = (values: unknown[]) => values.filter((value): value is string => typeof value === "string" && value !== "");
const choices = (values: unknown[], custom = false): FieldChoices => ({
  values: [...new Set(strings(values))],
  custom,
});

function edgeTargets(blueprint: unknown, path: Path): string[] | undefined {
  let scope = object(blueprint);
  let parent = scope;
  let index = 1;
  while (path[index] === "stages" && typeof path[index + 1] === "string") {
    parent = scope;
    scope = object(object(scope.stages)[path[index + 1]]);
    index += 2;
  }
  const entry = path[index] === "start";
  const edge = index + Number(entry);
  if (path[edge] !== "to") return undefined;
  if (path.length !== edge + 1 && path.at(-1) !== "stage") return undefined;
  return entry ? Object.keys(object(scope.stages)) : [...Object.keys(object(parent.stages)), "end"];
}

/** Choices use the same factory as the file being edited. A factory draft supplies its own references. */
export function factoryFieldChoices(view: Schemas["FactoryView"], resource: string, draft: Record<string, unknown>): ChoicesFor {
  const factory = resource === "factory" ? draft : object(view.factory?.document);
  const codeForges = strings(array(factory.codeForges));
  const workers = view.workers.map((worker) => worker.id);
  const stages = view.stages?.map((stage) => stage.name) ?? [];
  const secrets = strings(array(factory.secrets));
  const repositories = array(factory.repositories).map(object);

  return (path, node) => {
    if (path.some((part) => typeof part === "string" &&
      (part.startsWith("x-") || part === "mcpServers" || part === "filter"))) return undefined;
    const root = path[0];
    const field = path.at(-1);
    const parent = path.at(-2);
    if (node.$ref?.endsWith("#/$defs/codeForge")) {
      return choices([...Object.keys(BUILTIN_CODE_HOSTS), ...codeForges, ...repositories.map((repo) => repo.codeForge)], true);
    }
    if (resource === "factory" && path[0] === "blueprint") {
      const edges = edgeTargets(draft.blueprint, path);
      if (edges) return choices(edges);
      if (field === "file" && parent === "prompt") return choices(view.prompts.map((prompt) => prompt.file), true);
      if (path.length === 2 && field === "worker") {
        return choices(view.workers.filter((worker) => worker.role === "foreman").map((worker) => worker.id));
      }
    }
    if (field === "runner" && (path.length === 1 ||
      (path.length === 2 && (root === "workerDefaults" || root === "scorerDefaults" || root === "correctnessScorer")))) {
      return choices(view.runners.map((runner) => runner.id));
    }
    if (field === "worker" && (path.length === 1 || root === "blueprint" || root === "configurations")) return choices(workers);
    if (typeof field === "number" && path.length === 2) {
      if (parent === "spawnableBy") return choices(workers.filter((id) => resource !== `workers/${id}`));
      if (parent === "workers") return choices(workers);
      if (parent === "stages") return choices(stages);
    }
    if (field === "stage" && path.length === 1) return choices(stages);
    if (field === "secretName" || field === "registryCredentialSecretName") return choices(secrets, true);
    if (parent === "secrets" && !(resource === "factory" && path.length === 2)) return choices(secrets, true);
    if (parent === "tasks" && typeof field === "number") {
      const suite = view.benchmarks.find((suite) => suite.resource === resource);
      return choices(suite?.tasks.map((task) => task.slug) ?? []);
    }
    if ((path.includes("requiredRepos") || path.includes("startingRepoRefs")) &&
      (field === "owner" || field === "name" || field === "repo")) {
      const entry = object(path.slice(0, -1).reduce<unknown>((value, key) =>
        typeof key === "number" ? array(value)[key] : object(value)[key], draft));
      const matching = repositories.filter((repo) => {
        const host = hostForCodeForge(String(repo.codeForge ?? codeForges[0] ?? "github"));
        return typeof entry.codeForge !== "string" || host === hostForCodeForge(entry.codeForge);
      });
      if (field === "owner") return choices(matching.map((repo) => repo.owner), true);
      return choices(matching.filter((repo) => !entry.owner || repo.owner === entry.owner).map((repo) => repo.name), true);
    }
    if (node.examples?.length) {
      const examples = strings(node.examples);
      if (examples.length) return choices(examples, true);
    }
  };
}
