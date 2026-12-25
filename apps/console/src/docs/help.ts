import type { DocTarget } from "./guides.generated";

/** Where each part of the console points for help. A page places `<HelpLink topic="..." />`; to
 * move a page or rename a section, change only this map. A target that names no real guide
 * section fails the type check, because `DocTarget` is generated from the guides. */
export const HELP = {
  "work.repository": { target: "repositories#work-on-a-repository-from-the-console", label: "Working on any repository from the console" },
  "runs.start": { target: "repositories#deferred-repositories-choose-per-run", label: "Choosing repositories for a run" },
  "run.gate": { target: "building-features#5-answer-the-gate", label: "How gates work" },
  "run.visits": { target: "push-and-pull-requests#the-pattern", label: "How stages push and open the pull request" },
  "run.sessions": { target: "troubleshooting#the-session-fails-before-the-agent-starts", label: "When a session fails" },
  "factory.files": { target: "repositories#add-a-repository-to-an-existing-factory", label: "Adding a repository to the factory" },
  "blueprint": { target: "factory-files#the-blueprint", label: "How the blueprint works" },
  "runners.endpoints": { target: "runners-and-executors#names-endpoints-and-machines", label: "Runner names, endpoints and machines" },
  "deliveries.automations": { target: "automations#deliveries", label: "Deliveries and filters" },
  "fleet": { target: "operate-the-fleet#fleet-and-health", label: "Fleet and health" },
  "fleet.runs": { target: "operate-the-fleet#runs-and-gates-across-factories", label: "Runs across factories" },
  "fleet.gates": { target: "operate-the-fleet#runs-and-gates-across-factories", label: "Gates across factories" },
  "fleet.runners": { target: "runners-and-executors#a-session-from-claim-to-result", label: "The session queue" },
  "scores": { target: "scores-and-benchmarks#scorers", label: "Scorers and rescoring" },
  "settings": { target: "operate-the-fleet#factory-settings", label: "Factory settings" },
  "settings.secrets": { target: "security#secrets", label: "Where secrets come from" },
  "settings.identity": { target: "runners-and-executors#cloud-identity", label: "Cloud identity" },
  "settings.intake": { target: "automations", label: "Intake URLs and schedules" },
  "access": { target: "install-and-run#tokens", label: "Tokens and access" },
  "access.codehosts": { target: "repositories#register-a-code-host", label: "Registering code hosts" },
  "contributions": { target: "push-and-pull-requests#review-and-publish-changes", label: "How Forge pushes and opens pull requests" },
  "access.links": { target: "operate-the-fleet#watch-several-forges", label: "Watching several forges" },
  "runs": { target: "how-forge-works#a-run", label: "How a run works" },
  "workers": { target: "factory-files#workers", label: "Workers and how settings inherit" },
  "skills": { target: "factory-files#skills", label: "Skills" },
  "automations": { target: "automations#an-automation", label: "Writing an automation" },
  "webhooks": { target: "automations#from-a-webhook", label: "Webhooks and signatures" },
  "runner-files": { target: "factory-files#runners", label: "Runner files" },
  "fields.factory": { target: "factory-files#factoryyaml", label: "Factory definition fields" },
  "fields.deferred": { target: "repositories#deferred-repositories-choose-per-run", label: "Deferred repositories" },
  "fields.requiredRepos": { target: "repositories#required-repositories-always-with-a-worker", label: "Required repositories" },
  "fields.inheritance": { target: "factory-files#how-settings-inherit", label: "How settings inherit" },
  "fields.schedule": { target: "automations#on-a-schedule", label: "Setting a schedule" },
  "benchmarks": { target: "scores-and-benchmarks#benchmarks", label: "Benchmark suites and trials" },
} satisfies Record<string, { target: DocTarget; label: string }>;

export type HelpTopic = keyof typeof HELP;

const FILE_HELP: Record<string, HelpTopic> = {
  "factory.schema.json": "fields.factory",
  "worker.schema.json": "workers",
  "automation.schema.json": "automations",
  "runner.schema.json": "runner-files",
  "webhook.schema.json": "webhooks",
  "scorer.schema.json": "scores",
  "benchmark-suite.schema.json": "benchmarks",
  "benchmark-task.schema.json": "benchmarks",
  "skill": "skills",
};

export function factoryFieldTopic(file: string | undefined, path: (string | number)[]): HelpTopic | undefined {
  if (path.some((part) => typeof part === "string" && part.startsWith("x-"))) {
    return undefined;
  }
  if (path[0] === "blueprint") return "blueprint";
  if (path[0] === "repositories") return path.includes("deferred") ? "fields.deferred" : "factory.files";
  if (path[0] === "codeForges") return "access.codehosts";
  if (path[0] === "cloudProviders") return "settings.identity";
  if (path.includes("requiredRepos")) return "fields.requiredRepos";
  if (path.includes("secrets")) return "settings.secrets";
  if (path.includes("harness") || path.includes("mcpServers")) return "fields.inheritance";
  if (file === "automation.schema.json" && path.includes("schedule")) return "fields.schedule";
  return file ? FILE_HELP[file] : undefined;
}
