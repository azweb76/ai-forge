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
  "setup.executor": { target: "runners-and-executors#executors", label: "Executors and their placeholders" },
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
  "contributions": { target: "push-and-pull-requests#follow-a-contribution", label: "How Forge pushes and opens pull requests" },
  "settings.changes": { target: "operate-the-fleet#publish-factory-edits-as-a-pull-request", label: "Publishing factory edits" },
  "settings.repositories": { target: "operate-the-fleet#publish-factory-edits-as-a-pull-request", label: "The factory's own repository" },
  "access.links": { target: "operate-the-fleet#watch-several-forges", label: "Watching several forges" },
  "runs": { target: "how-forge-works#a-run", label: "How a run works" },
  "workers": { target: "factory-files#workers", label: "Workers and how settings inherit" },
  "skills": { target: "factory-files#skills", label: "Skills" },
  "automations": { target: "automations#an-automation", label: "Writing an automation" },
  "webhooks": { target: "automations#from-a-webhook", label: "Webhooks and signatures" },
  "runner-files": { target: "factory-files#runners", label: "Runner files" },
  "benchmarks": { target: "scores-and-benchmarks#benchmarks", label: "Benchmark suites and trials" },
} satisfies Record<string, { target: DocTarget; label: string }>;

export type HelpTopic = keyof typeof HELP;
