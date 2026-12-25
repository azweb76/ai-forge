import type { Client, Schemas } from "@/api/client";

export const FINISHED = new Set(["done", "failed", "cancelled"]);
export const SESSION_FINISHED = new Set(["finished", "failed", "cancelled"]);

type ActiveSession = Pick<Schemas["SessionView"], "status" | "kind" | "attempt" | "machine">;

/** This describes the session, independent of the lifecycle of its run. */
export function sessionActivity(session: ActiveSession): string | undefined {
  switch (session.status) {
    case "ready":
      return session.attempt > 0 ? "Waiting to retry" : "Waiting for a runner";
    case "preparing":
      return session.machine ? `Preparing on ${session.machine}` : "Preparing to execute";
    case "running":
      if (session.kind === "routing") return "Choosing the next stage";
      if (session.kind === "scorer") return "Scoring";
      return session.machine ? `Executing on ${session.machine}` : "Executing stage";
  }
}

/** Gates and terminal runs take precedence over sessions, including outstanding judges. */
function lifecycleActivity(status: string, hasGate: boolean): string | undefined {
  switch (status) {
    case "done":
      return "Run completed";
    case "failed":
      return "Run failed";
    case "cancelled":
      return "Run cancelled";
  }
  if (status === "gated" || hasGate) return "Waiting for a gate answer";
}

export function runActivity(run: Schemas["Run"]) {
  const lifecycle = lifecycleActivity(run.status, run.openGates.length > 0);
  if (lifecycle) return { label: lifecycle };

  const visits = new Map(run.visits.map((visit) => [visit.seq, visit]));
  const session = run.status === "running" ? [...run.sessions].reverse().find((candidate) => {
    if (candidate.kind !== "stage" && candidate.kind !== "routing") return false;
    if (!sessionActivity(candidate)) return false;
    const visit = visits.get(candidate.visit);
    return visit?.status === (candidate.kind === "routing" ? "routing" : "active");
  }) : undefined;
  if (!session) return { label: "Current activity is unavailable" };

  const visit = visits.get(session.visit);
  const worker = run.packet?.session === session.id
    ? run.packet.worker
    : session.kind === "stage" || visit?.mode === "start" ? visit?.worker : undefined;
  return { label: sessionActivity(session), session, worker, endpoint: session.runner ?? "host" };
}

export type RunListEntry = Schemas["RunSummary"] & { activity?: string };

/** Each request is scoped to one forge. Match only sessions in the run's own factory. */
export async function withQueueActivity(
  api: Client,
  runs: Schemas["RunSummary"][],
  scope: { factory: string } | { filter?: string },
  signal: AbortSignal,
): Promise<RunListEntry[]> {
  let sessions: Schemas["QueuedSession"][] = [];
  if (runs.some((run) => run.status === "running") && !signal.aborted) {
    try {
      const queueSignal = AbortSignal.any([signal, AbortSignal.timeout(2000)]);
      const { data } = "factory" in scope
        ? await api.GET("/factories/{factory}/sessions", { params: { path: scope }, signal: queueSignal })
        : await api.GET("/fleet/sessions", { params: { query: { factory: scope.filter } }, signal: queueSignal });
      sessions = data?.sessions ?? [];
    } catch {
      // The run list remains usable when queue data is unavailable.
    }
  }

  const keys = (factory: string, runId: string) => JSON.stringify([factory, runId]);
  const primaryByRun = new Map<string, Schemas["QueuedSession"] | null>();
  for (const session of sessions) {
    if (session.kind !== "stage" && session.kind !== "routing") continue;
    if (!sessionActivity(session)) continue;
    const key = keys(session.factory, session.run);
    // The queue lacks visit sequence numbers. Multiple matches don't identify a current visit.
    primaryByRun.set(key, primaryByRun.has(key) ? null : session);
  }

  return runs.map((run) => {
    const primary = primaryByRun.get(keys(run.factory, run.id));
    const activity = run.status === "gated" || run.openGates?.length
      ? lifecycleActivity(run.status, true)
      : run.status === "running" && primary ? sessionActivity(primary) : undefined;
    return { ...run, activity };
  });
}
