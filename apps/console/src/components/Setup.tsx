"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import YAML from "yaml";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { loadFactory } from "./Factory";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Grid from "@mui/material/Grid";
import Typography from "@mui/material/Typography";
import { A, Diagnostics, Field, Hint, Notice, Panel, at, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { AddFactory } from "./Settings";
import Add from "@mui/icons-material/Add";
import SaveOutlined from "@mui/icons-material/SaveOutlined";

type Step = { label: string; state: "waiting" | "done" | "skipped" | "failed"; detail?: string; problem?: Schemas["Problem"] };

function repos(text: string): { owner: string; name: string }[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const [owner, name] = l.split("/", 2);
      return { owner: owner?.trim() ?? "", name: name?.trim() ?? "" };
    });
}

function argv(text: string): string[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
}

/** The setup wizard: the factory's name and repositories, the foreman, a first stage, the linux
 * runner, and the agent command. Each file goes through `putFactoryResource`, so Forge validates
 * every step; the agent command goes through `putExecutor`. Forge never commits. */
export default function Setup({
  session,
  onFactoriesChanged,
}: {
  session: Session;
  onFactoriesChanged: () => Promise<void>;
}) {
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(async () => {
    try {
      setView(await loadFactory(session));
    } catch (e) {
      setError(describe(e));
    }
  }, [session]);
  useEffect(() => {
    void load();
  }, [load]);
  if (error) return <Notice tone="bad">{error}</Notice>;
  if (!view) return <Hint>Loading…</Hint>;
  return (
    <>
      <PageTitle>
        Setup
      </PageTitle>
      {view.factory ? <EditFactory session={session} view={view} onDone={load} /> : <NewFactory session={session} view={view} onDone={load} />}
      <Executor session={session} />
      {session.admin ? <Panel><AddFactory api={session.api} forge={session.forge} onAdded={onFactoriesChanged} /></Panel> : null}
    </>
  );
}

function StepList({ steps }: { steps: Step[] }) {
  if (!steps.length) return null;
  return (
    <Box component="ol" aria-label="Setup steps" sx={{ pl: 3, mt: 2 }}>
      {steps.map((s, i) => (
        <Typography
          component="li"
          key={i}
          color={s.state === "failed" ? "error.main" : s.state === "done" ? "success.main" : "text.secondary"}
        >
          {s.label}: {s.state}
          {s.detail ? <span> ({s.detail})</span> : null}
          {s.problem ? <Diagnostics items={s.problem.diagnostics?.filter((d) => d.severity !== "note")} /> : null}
        </Typography>
      ))}
    </Box>
  );
}

function NewFactory({ session, view, onDone }: { session: Session; view: Schemas["FactoryView"]; onDone: () => Promise<void> }) {
  const [name, setName] = useState("");
  const [repoText, setRepoText] = useState("");
  const [foreman, setForeman] = useState(
    "You run this factory. Take the request, decide what it asks for, and route the work. A person reviews and merges; you never merge.",
  );
  const [stagePrompt, setStagePrompt] = useState("Do the change the request asks for, test it, and push a branch.");
  const [image, setImage] = useState("node:22-bookworm");
  const [harness, setHarness] = useState("claude-code");
  const [model, setModel] = useState("sonnet");
  const [steps, setSteps] = useState<Step[]>([]);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    const have = new Set([
      ...view.workers.map((w) => w.resource),
      ...view.prompts.map((p) => p.resource),
      ...view.runners.map((r) => r.resource),
    ]);
    const factory = {
      schemaVersion: "0.1",
      name,
      codeForges: ["github"],
      repositories: repos(repoText),
      workerDefaults: { runner: "linux", harness: { type: harness, model } },
      blueprint: {
        worker: "foreman",
        start: { to: "work" },
        stages: { work: { worker: "foreman", prompt: { file: "stages/work.md" }, to: "end" } },
      },
    };
    const files: [string, string, string][] = [
      ["The foreman", "workers/foreman", `---\ndescription: Runs the factory and routes its work.\nworkerRole: foreman\n---\n${foreman.trim()}\n`],
      ["The first stage's prompt", "prompts/stages/work.md", `${stagePrompt.trim()}\n`],
      ["The linux runner", "runners/linux", YAML.stringify({ platform: { os: "linux", linux: { dockerImage: image } } })],
      ["factory.yaml", "factory", YAML.stringify(factory)],
    ];
    const out: Step[] = files.map(([label]) => ({ label, state: "waiting" }));
    setSteps([...out]);
    for (let i = 0; i < files.length; i++) {
      const [, resource, content] = files[i];
      if (have.has(resource)) {
        out[i] = { ...out[i], state: "skipped", detail: "it already exists" };
        setSteps([...out]);
        continue;
      }
      const r = await putResource(session.api, session.factory, resource, content, null);
      out[i] = r.ok
        ? { ...out[i], state: "done", detail: r.written.file }
        : { ...out[i], state: "failed", detail: r.problem.detail, problem: r.problem };
      setSteps([...out]);
      if (!r.ok) break;
    }
    setBusy(false);
    await onDone();
  }

  return (
    <Panel>
      <Typography variant="h2" gutterBottom>
        Create the factory
      </Typography>
      <Hint>
        This tree has no <code>factory.yaml</code>. These steps write a foreman, one stage, a linux runner and
        factory.yaml. Edit them afterwards on the Factory and Blueprint pages, and commit them yourself.
      </Hint>
      <form onSubmit={submit}>
        <Field id="setup-name" label="Factory name" value={name} onChange={(e) => setName(e.target.value)} />
        <Field
          id="setup-repos"
          label="Repositories, one owner/name per line"
          mono
          rows={2}
          value={repoText}
          onChange={(e) => setRepoText(e.target.value)}
        />
        <Field id="setup-foreman" label="Foreman prompt" rows={3} value={foreman} onChange={(e) => setForeman(e.target.value)} />
        <Field id="setup-stage" label="First stage prompt" rows={2} value={stagePrompt} onChange={(e) => setStagePrompt(e.target.value)} />
        <Grid container spacing={2}>
          <Grid size={{ xs: 12, md: 6 }}>
            <Field id="setup-image" label="Linux runner image" value={image} onChange={(e) => setImage(e.target.value)} />
          </Grid>
          <Grid size={{ xs: 6, md: 3 }}>
            <Field id="setup-harness" label="Harness type" value={harness} onChange={(e) => setHarness(e.target.value)} />
          </Grid>
          <Grid size={{ xs: 6, md: 3 }}>
            <Field id="setup-model" label="Model" value={model} onChange={(e) => setModel(e.target.value)} />
          </Grid>
        </Grid>
        <Button startIcon={<Add />}
          variant="contained"
          type="submit"
          disabled={busy || !name.trim() || repos(repoText).length === 0}
          sx={{ mt: 1 }}
        >
          Create the factory
        </Button>
      </form>
      <StepList steps={steps} />
    </Panel>
  );
}

function EditFactory({ session, view, onDone }: { session: Session; view: Schemas["FactoryView"]; onDone: () => Promise<void> }) {
  const source = view.factory?.source ?? "";
  const doc = YAML.parseDocument(source);
  const current = (doc.toJS() ?? {}) as { name?: string; repositories?: { owner: string; name: string }[] };
  const [name, setName] = useState(current.name ?? "");
  const [repoText, setRepoText] = useState((current.repositories ?? []).map((r) => `${r.owner}/${r.name}`).join("\n"));
  const [result, setResult] = useState<Step | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    // Edit the parsed document so comments and the rest of the file stay as they are.
    const d = YAML.parseDocument(source);
    d.set("name", name);
    const existing = (current.repositories ?? []) as Record<string, unknown>[];
    const next = repos(repoText).map((r) => existing.find((x) => x.owner === r.owner && x.name === r.name) ?? r);
    d.set("repositories", d.createNode(next));
    const r = await putResource(session.api, session.factory, "factory", d.toString(), view.factory?.etag ?? null);
    setResult(
      r.ok
        ? { label: "factory.yaml", state: "done", detail: "saved" }
        : {
            label: "factory.yaml",
            state: "failed",
            detail: r.status === 412 ? "factory.yaml changed since this page loaded; reload it" : r.problem.detail,
            problem: r.problem,
          },
    );
    if (r.ok) await onDone();
  }

  return (
    <Panel>
      <Typography variant="h2" gutterBottom>
        Factory
      </Typography>
      <form onSubmit={submit}>
        <Field id="setup-name" label="Factory name" value={name} onChange={(e) => setName(e.target.value)} />
        <Field
          id="setup-repos"
          label="Repositories, one owner/name per line"
          mono
          rows={2}
          value={repoText}
          onChange={(e) => setRepoText(e.target.value)}
        />
        <Button startIcon={<SaveOutlined />} variant="contained" type="submit" sx={{ mt: 1 }}>
          Save factory.yaml
        </Button>
      </form>
      {result ? <StepList steps={[result]} /> : null}
      <Hint sx={{ mt: 2, mb: 0 }}>
        Workers, prompts and runners are on the <A href={at(session.factory, "/files")}>Files</A> page; stages on the{" "}
        <A href={at(session.factory, "/blueprint")}>Blueprint</A> page.
      </Hint>
    </Panel>
  );
}

function Executor({ session }: { session: Session }) {
  const [harness, setHarness] = useState("claude-code");
  const [text, setText] = useState("claude\n-p\n--model\n{model}");
  const [result, setResult] = useState<Schemas["Executor"] | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    setResult(null);
    const { data, error } = await session.api.PUT("/factories/{factory}/executors/{harness}", {
      params: { path: { factory: session.factory, harness } },
      body: { argv: argv(text) },
    });
    if (data) setResult(data);
    else setError(describe(error));
  }

  return (
    <Panel>
      <HelpHeading variant="h2" topic="setup.executor">
        Agent command
      </HelpHeading>
      <Hint>
        The command <code>forge agent</code> runs for workers of one harness type, one argument per line, run without a
        shell. Forge fills in <code>{"{model}"}</code>, <code>{"{reasoningLevel}"}</code>, <code>{"{packet}"}</code>,{" "}
        <code>{"{result}"}</code> and <code>{"{workspace}"}</code>. It replaces this factory&apos;s command for that type; a factory with none uses the forge-wide default from{" "}
        <code>FORGE_EXECUTORS</code>.
      </Hint>
      <form onSubmit={submit}>
        <Field id="exec-harness" label="Harness type" value={harness} onChange={(e) => setHarness(e.target.value)} />
        <Field id="exec-argv" label="Arguments" mono rows={4} value={text} onChange={(e) => setText(e.target.value)} />
        <Button startIcon={<SaveOutlined />}
          variant="contained"
          type="submit"
          disabled={!harness.trim() || argv(text).length === 0}
          sx={{ mt: 1 }}
        >
          Save command
        </Button>
      </form>
      {result ? (
        <Notice tone="good">
          Saved the {result.harness} command: <code>{result.argv.join(" ")}</code>, set by {result.updatedBy}.
        </Notice>
      ) : null}
      {error ? <Notice tone="bad">{error}</Notice> : null}
    </Panel>
  );
}
