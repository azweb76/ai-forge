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
  "fleet": { target: "operate-the-fleet#fleet-and-health", label: "Fleet and health" },
  "fleet.runs": { target: "operate-the-fleet#runs-and-gates-across-factories", label: "Runs across factories" },
  "fleet.gates": { target: "operate-the-fleet#runs-and-gates-across-factories", label: "Gates across factories" },
  "fleet.runners": { target: "operate-the-fleet#runs-and-gates-across-factories", label: "The session queue" },
  "definitions": { target: "operate-the-fleet#edit-a-factorys-files", label: "Editing a factory's files" },
  "scores": { target: "operate-the-fleet#scores", label: "Scores and rescoring" },
  "settings": { target: "operate-the-fleet#factory-settings", label: "Factory settings" },
  "settings.secrets": { target: "operate-the-fleet#factory-settings", label: "Where secrets come from" },
  "settings.identity": { target: "operate-the-fleet#factory-settings", label: "Cloud identity" },
  "settings.intake": { target: "operate-the-fleet#factory-settings", label: "Intake URLs and schedules" },
  "access": { target: "operate-the-fleet#access-and-history", label: "Tokens and access" },
  "access.codehosts": { target: "repositories#register-a-code-host", label: "Registering code hosts" },
  "contributions": { target: "push-and-pull-requests#follow-a-contribution", label: "How Forge pushes and opens pull requests" },
  "settings.changes": { target: "operate-the-fleet#publish-factory-edits-as-a-pull-request", label: "Publishing factory edits" },
  "settings.repositories": { target: "operate-the-fleet#publish-factory-edits-as-a-pull-request", label: "The factory's own repository" },
  "access.links": { target: "operate-the-fleet#watch-several-forges", label: "Watching several forges" },
} satisfies Record<string, { target: DocTarget; label: string }>;

export type HelpTopic = keyof typeof HELP;
