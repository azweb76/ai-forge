import type { DocTarget } from "./guides.generated";

/** Where each part of the console points for help. A page places `<HelpLink topic="..." />`; to
 * move a page or rename a section, change only this map. A target that names no real guide
 * section fails the type check, because `DocTarget` is generated from the guides. */
export const HELP = {
  "runs.start": { target: "repositories#deferred-repositories-choose-per-run", label: "Choosing repositories for a run" },
  "run.gate": { target: "building-features#5-answer-the-gate", label: "How gates work" },
  "run.visits": { target: "push-and-pull-requests#the-pattern", label: "How stages push and open the pull request" },
  "run.sessions": { target: "troubleshooting#the-session-fails-before-the-agent-starts", label: "When a session fails" },
  "factory.files": { target: "repositories#add-a-repository-to-an-existing-factory", label: "Adding a repository to the factory" },
  "blueprint": { target: "new-repository#a-blueprint-stage-for-new-projects", label: "Stages for new projects" },
  "setup.executor": { target: "building-features#2-start-the-server-with-the-executor-and-the-secrets", label: "Executors and secrets" },
  "runners.endpoints": { target: "push-and-pull-requests#in-a-container", label: "Pushing from a container" },
  "deliveries.automations": { target: "repositories#runs-from-issues", label: "Runs from issues" },
} satisfies Record<string, { target: DocTarget; label: string }>;

export type HelpTopic = keyof typeof HELP;
