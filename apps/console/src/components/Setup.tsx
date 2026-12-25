"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import YAML from "yaml";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { Editor, items, loadFactory } from "./Factory";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Typography from "@mui/material/Typography";
import { A, Diagnostics, Field, Hint, Notice, Panel, PageTitle, at } from "./ui";
import Stack from "@mui/material/Stack";
import { AddFactory } from "./Settings";
import { STARTER_FILES } from "./starter.generated";
import Add from "@mui/icons-material/Add";

type Step = { label: string; state: "waiting" | "done" | "skipped" | "failed"; detail?: string; problem?: Schemas["Problem"] };

/** Initializes an empty factory from the bundled files and edits its basic settings. */
export default function Setup({
  session,
  onFactoriesChanged,
  section = "",
  configuration = false,
}: {
  session: Session;
  onFactoriesChanged: () => Promise<void>;
  section?: string;
  configuration?: boolean;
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
  const sections: Record<string, { title: string; fields: string[] }> = {
    repositories: { title: "Repositories", fields: ["codeForges", "repositories"] },
    blueprint: { title: "Blueprint fields", fields: ["blueprint"] },
  };
  const selected = Object.hasOwn(sections, section) ? sections[section] : undefined;
  return (
    <>
      <PageTitle>{view.factory && configuration ? selected?.title ?? "Configuration" : "Setup"}</PageTitle>
      {view.factory ? (
        <EditFactory key={section} session={session} view={view} onDone={load} rootFields={selected?.fields} />
      ) : <NewFactory session={session} onDone={load} />}
      {session.admin && !configuration ? <Panel><AddFactory api={session.api} forge={session.forge} onAdded={onFactoriesChanged} authoring={session.phases.includes(13)} /></Panel> : null}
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

function NewFactory({ session, onDone }: { session: Session; onDone: () => Promise<void> }) {
  const [name, setName] = useState("");
  const [steps, setSteps] = useState<Step[]>([]);
  const [busy, setBusy] = useState(false);
  const directory = session.factories.find((factory) => factory.id === session.factory)?.source;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || busy) return;
    setBusy(true);
    const out: Step[] = STARTER_FILES.map(({ file }) => ({ label: file, state: "waiting" }));
    setSteps([...out]);
    try {
      for (const [index, { resource, file, source }] of STARTER_FILES.entries()) {
        let content: string = source;
        if (resource === "factory") {
          const doc = YAML.parseDocument(source);
          doc.set("name", name.trim());
          content = doc.toString();
        }
        try {
          const saved = await putResource(session.api, session.factory, resource, content, null);
          if (saved.ok) {
            out[index] = { label: file, state: "done" };
          } else if (saved.status === 412 && saved.problem.content === content && resource !== "factory") {
            // Continue after a previous partial save only if the existing file is the starter file.
            out[index] = { label: file, state: "skipped", detail: "starter file already saved" };
          } else {
            out[index] = { label: file, state: "failed", detail: saved.problem.detail, problem: saved.problem };
            return;
          }
        } catch (error) {
          out[index] = { label: file, state: "failed", detail: describe(error) };
          return;
        } finally {
          setSteps([...out]);
        }
      }
      await onDone();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Panel label="Create the factory">
      <Typography variant="h2" gutterBottom>Create the factory</Typography>
      <Hint>Use the Local starter to run a single planning stage on the host.</Hint>
      {directory ? <Hint>Factory files will be saved to <code>{directory}</code>.</Hint> : null}
      <form onSubmit={submit}>
        <Field id="setup-name" label="Factory name" value={name} onChange={(e) => setName(e.target.value)} />
        <Button startIcon={<Add />} variant="contained" type="submit" disabled={busy || !name.trim()} sx={{ mt: 1 }}>
          Create the factory
        </Button>
      </form>
      <StepList steps={steps} />
    </Panel>
  );
}

function EditFactory({ session, view, onDone, rootFields }: {
  session: Session;
  view: Schemas["FactoryView"];
  onDone: () => Promise<void>;
  rootFields?: string[];
}) {
  const directory = session.factories.find((factory) => factory.id === session.factory)?.source;
  return (
    <>
      {directory ? <Hint>Factory settings are saved to <code>{directory}/factory.yaml</code>.</Hint> : null}
      <Stack direction="row" spacing={2} sx={{ mb: 2 }}>
        {rootFields ? <A href={at(session.factory, "/configuration")}>All factory fields</A> : (
          <>
            <A href={at(session.factory, "/configuration/repositories")}>Repositories</A>
            <A href={at(session.factory, "/configuration/blueprint")}>Blueprint fields</A>
          </>
        )}
      </Stack>
      <Editor session={session} resource="factory" item={items(view).find((item) => item.resource === "factory") ?? null}
        view={view} onSaved={onDone} rootFields={rootFields} />
    </>
  );
}
