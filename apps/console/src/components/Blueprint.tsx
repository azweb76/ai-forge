"use client";

import { useCallback, useEffect, useState } from "react";
import YAML from "yaml";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { loadFactory } from "./Factory";
import Button from "@mui/material/Button";
import Grid from "@mui/material/Grid";
import Stack from "@mui/material/Stack";
import TextField from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Typography from "@mui/material/Typography";
import { A, Diagnostics, Field, Hint, Muted, Notice, Panel, SelectField, at } from "./ui";
import { HelpHeading } from "./Docs";
import SaveOutlined from "@mui/icons-material/SaveOutlined";
import Restore from "@mui/icons-material/Restore";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import EditOutlined from "@mui/icons-material/EditOutlined";
import Add from "@mui/icons-material/Add";

type Edge = { stage: string; when?: string; [k: string]: unknown };
type Gate = { prompt?: string; outputs?: string; [k: string]: unknown };
type Stage = {
  worker?: string;
  description?: string;
  inputs?: string;
  outputs?: string;
  prompt?: { file?: string; [k: string]: unknown };
  gates?: Record<string, Gate>;
  to?: Edge[] | unknown;
  stages?: unknown;
  [k: string]: unknown;
};
type BlueprintDoc = { worker?: string; start?: { to?: unknown; [k: string]: unknown }; stages?: Record<string, Stage>; [k: string]: unknown };

/** The text of the top-level `blueprint:` mapping in factory.yaml, without its key. */
export function blueprintText(factoryYaml: string): string {
  const lines = factoryYaml.split("\n");
  const at = lines.findIndex((l) => /^blueprint:\s*(#.*)?$/.test(l));
  if (at < 0) return "";
  const body: string[] = [];
  for (const l of lines.slice(at + 1)) {
    if (l.trim() !== "" && !/^\s/.test(l)) break;
    body.push(l);
  }
  while (body.length && body[body.length - 1].trim() === "") body.pop();
  const indent = Math.min(...body.filter((l) => l.trim()).map((l) => l.length - l.trimStart().length));
  return body.map((l) => l.slice(Math.min(indent, l.length - l.trimStart().length))).join("\n") + "\n";
}

/** The blueprint: stages, their workers and prompts, gates, and the edges between them. Saving
 * sends the mapping to `putFactoryResource` as the `blueprint` resource. */
export default function Blueprint({ session }: { session: Session }) {
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [bp, setBp] = useState<BlueprintDoc | null>(null);
  const [raw, setRaw] = useState("");
  const [mode, setMode] = useState<"form" | "yaml">("form");
  const [etag, setEtag] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [problem, setProblem] = useState<{ status: number; p: Schemas["Problem"] } | null>(null);
  const [saved, setSaved] = useState<Schemas["FactoryResourceWritten"] | null>(null);

  const load = useCallback(async () => {
    try {
      const v = await loadFactory(session);
      setView(v);
      const text = blueprintText(v.factory?.source ?? "");
      setRaw(text);
      setBp((YAML.parse(text) as BlueprintDoc) ?? { stages: {} });
      setEtag(v.blueprint?.etag ?? null);
      setError(null);
    } catch (e) {
      setError(describe(e));
    }
  }, [session]);
  useEffect(() => {
    void load();
  }, [load]);

  if (error) return <Notice tone="bad">{error}</Notice>;
  if (!view || !bp) return <Hint>Loading…</Hint>;
  if (!view.factory) {
    return (
      <Notice tone="warn">
        There is no <code>factory.yaml</code> yet. <A href={at(session.factory, "/setup")}>Set up the factory</A> first.
      </Notice>
    );
  }

  const workers = view.workers.map((w) => w.id);
  const stages = bp.stages ?? {};
  const names = Object.keys(stages);
  const update = (next: BlueprintDoc) => {
    setBp({ ...next });
    setRaw(YAML.stringify(next, { lineWidth: 100 }));
  };
  const setStage = (name: string, s: Stage) => update({ ...bp, stages: { ...stages, [name]: s } });

  async function save() {
    setProblem(null);
    setSaved(null);
    const text = mode === "yaml" ? raw : YAML.stringify(bp, { lineWidth: 100 });
    const r = await putResource(session.api, session.factory, "blueprint", text, etag);
    if (r.ok) {
      setSaved(r.written);
      await load();
    } else setProblem({ status: r.status, p: r.problem });
  }

  return (
    <>
      <HelpHeading variant="h1" topic="blueprint">
        Blueprint
      </HelpHeading>
      <Panel>
        <Stack direction="row" spacing={2} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap" }}>
          <ToggleButtonGroup size="small" exclusive value={mode} aria-label="Blueprint view">
            <ToggleButton
              value="form"
              onClick={() => {
                try {
                  setBp((YAML.parse(raw) as BlueprintDoc) ?? {});
                  setMode("form");
                } catch (e) {
                  setError(describe(e, "The YAML does not parse."));
                }
              }}
            >
              Stages
            </ToggleButton>
            <ToggleButton value="yaml" onClick={() => setMode("yaml")}>
              YAML
            </ToggleButton>
          </ToggleButtonGroup>
          <A href={at(session.factory, "/configuration/blueprint")}>Edit all blueprint fields</A>
          <Muted variant="body2">
            Saving from the stage form rewrites the blueprint block without its comments; the YAML view keeps them.
          </Muted>
        </Stack>
      </Panel>
      {mode === "yaml" ? (
        <Panel>
          <Field
            id="blueprint-yaml"
            label={
              <>
                The <code>blueprint:</code> mapping of factory.yaml
              </>
            }
            mono
            rows={24}
            maxRows={48}
            value={raw}
            onChange={(e) => setRaw(e.target.value)}
            slotProps={{ htmlInput: { spellCheck: false } }}
          />
        </Panel>
      ) : (
        <>
          <Panel>
            <Grid container spacing={2}>
              <Grid size={{ xs: 12, md: 6 }}>
                <SelectField
                  id="bp-worker"
                  label="Foreman (drives the root scope)"
                  value={bp.worker ?? ""}
                  onChange={(e) => update({ ...bp, worker: e.target.value })}
                >
                  <option value="" />
                  {workers.map((w) => (
                    <option key={w}>{w}</option>
                  ))}
                </SelectField>
              </Grid>
              <Grid size={{ xs: 12, md: 6 }}>
                {typeof bp.start?.to === "string" || bp.start?.to === undefined ? (
                  <SelectField
                    id="bp-start"
                    label="First stage"
                    value={(bp.start?.to as string) ?? ""}
                    onChange={(e) => update({ ...bp, start: { ...(bp.start ?? {}), to: e.target.value } })}
                  >
                    <option value="" />
                    {names.map((n) => (
                      <option key={n}>{n}</option>
                    ))}
                  </SelectField>
                ) : (
                  <Hint sx={{ mt: 2 }}>First stage: conditional entry; edit it in the YAML view.</Hint>
                )}
              </Grid>
            </Grid>
          </Panel>
          {names.map((name) => (
            <StageForm
              key={name}
              factory={session.factory}
              name={name}
              stage={stages[name]}
              workers={workers}
              stageNames={names}
              onChange={(s) => setStage(name, s)}
              onRemove={() => {
                const next = { ...stages };
                delete next[name];
                update({ ...bp, stages: next });
              }}
            />
          ))}
          <AddStage
            names={names}
            onAdd={(n) => setStage(n, { worker: bp.worker, prompt: { file: `stages/${n}.md` }, to: "end" })}
          />
        </>
      )}
      <Panel>
        <Stack direction="row" spacing={2} sx={{ alignItems: "center" }}>
          <Button startIcon={<SaveOutlined />} variant="contained" onClick={save}>
            Save blueprint
          </Button>
          <Muted variant="body2">Forge validates the whole tree first; an edit that adds errors is refused.</Muted>
        </Stack>
        {saved ? (
          <Notice tone="good">
            Saved the blueprint in <code>{saved.file}</code>.
            <Diagnostics items={saved.report.diagnostics.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
        {problem?.status === 412 ? (
          <Notice tone="warn">
            factory.yaml changed since this page loaded, so nothing was saved.{" "}
            <Button startIcon={<Restore />} variant="outlined" onClick={() => void load()}>
              Load the version on disk
            </Button>
          </Notice>
        ) : problem ? (
          <Notice tone="bad">
            <Typography variant="body2">{problem.p.detail ?? "The blueprint was not saved."}</Typography>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </Panel>
    </>
  );
}

function StageForm({
  factory,
  name,
  stage,
  workers,
  stageNames,
  onChange,
  onRemove,
}: {
  factory: string;
  name: string;
  stage: Stage;
  workers: string[];
  stageNames: string[];
  onChange: (s: Stage) => void;
  onRemove: () => void;
}) {
  const id = (k: string) => `stage-${name}-${k}`;
  // `to: implement` is one edge with no condition.
  const edges = Array.isArray(stage.to)
    ? (stage.to as Edge[])
    : typeof stage.to === "string"
      ? [{ stage: stage.to }]
      : stage.to === undefined
        ? []
        : null;
  const setEdges = (next: Edge[]) =>
    onChange({
      ...stage,
      to: next.length === 1 && !next[0].when && Object.keys(next[0]).length === 1 ? next[0].stage : next,
    });
  const gates = stage.gates ?? {};
  const text = (k: "description" | "inputs" | "outputs", label: string) => (
    <Grid size={{ xs: 12, md: 6 }}>
      <Field id={id(k)} label={label} value={(stage[k] as string) ?? ""} onChange={(e) => onChange({ ...stage, [k]: e.target.value || undefined })} />
    </Grid>
  );
  const promptFile = stage.prompt?.file;
  return (
    <Panel label={`Stage ${name}`}>
      <Stack direction="row" sx={{ justifyContent: "space-between", alignItems: "center" }}>
        <Typography variant="h2">{name}</Typography>
        <Button startIcon={<DeleteOutlined />} color="error" onClick={onRemove}>
          Remove stage
        </Button>
      </Stack>
      <Grid container spacing={2}>
        <Grid size={{ xs: 12, md: 6 }}>
          <SelectField
            id={id("worker")}
            label="Stage worker"
            value={stage.worker ?? ""}
            onChange={(e) => onChange({ ...stage, worker: e.target.value || undefined })}
          >
            <option value="" />
            {workers.map((w) => (
              <option key={w}>{w}</option>
            ))}
          </SelectField>
        </Grid>
        <Grid size={{ xs: 12, md: 6 }}>
          <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
            <Field
              id={id("prompt")}
              label="Prompt file"
              value={promptFile ?? ""}
              onChange={(e) => onChange({ ...stage, prompt: { ...(stage.prompt ?? {}), file: e.target.value } })}
            />
            {promptFile ? (
              <Button startIcon={<EditOutlined />} href={at(factory, `/files/prompts/${promptFile}`)} sx={{ whiteSpace: "nowrap", flexShrink: 0 }}>
                Edit prompt
              </Button>
            ) : null}
          </Stack>
        </Grid>
        {text("description", "Stage description")}
        {text("inputs", "Stage inputs")}
        {text("outputs", "Stage outputs")}
      </Grid>
      {stage.stages ? <Hint sx={{ mt: 1 }}>This stage has nested stages; edit them in the YAML view.</Hint> : null}
      <Typography variant="h3" sx={{ mt: 2, mb: 1 }}>
        Gates
      </Typography>
      {Object.entries(gates).map(([g, gate]) => (
        <Grid container spacing={2} key={g} sx={{ mb: 1 }}>
          <Grid size={{ xs: 12, md: 6 }}>
            <Field
              id={id(`gate-${g}-prompt`)}
              label={
                <>
                  Gate <code>{g}</code>: question for the person
                </>
              }
              value={gate.prompt ?? ""}
              onChange={(e) => onChange({ ...stage, gates: { ...gates, [g]: { ...gate, prompt: e.target.value } } })}
            />
          </Grid>
          <Grid size={{ xs: 12, md: 6 }}>
            <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
              <Field
                id={id(`gate-${g}-outputs`)}
                label="Expected gate answers"
                value={gate.outputs ?? ""}
                onChange={(e) => onChange({ ...stage, gates: { ...gates, [g]: { ...gate, outputs: e.target.value } } })}
              />
              <Button startIcon={<DeleteOutlined />}
                color="error"
                onClick={() => {
                  const next = { ...gates };
                  delete next[g];
                  onChange({ ...stage, gates: Object.keys(next).length ? next : undefined });
                }}
              >
                Remove
              </Button>
            </Stack>
          </Grid>
        </Grid>
      ))}
      <AddName
        label="Add gate"
        inputLabel="Gate name"
        taken={Object.keys(gates)}
        onAdd={(g) => onChange({ ...stage, gates: { ...gates, [g]: { prompt: "", outputs: "" } } })}
      />
      <Typography variant="h3" sx={{ mt: 2, mb: 1 }}>
        Next
      </Typography>
      {edges === null ? (
        <Hint>These edges are not a list; edit them in the YAML view.</Hint>
      ) : (
        <>
          {edges.map((e, i) => (
            <Stack key={i} direction="row" spacing={1} sx={{ alignItems: "center", mb: 1 }}>
              <SelectField
                label="Next stage"
                ariaLabel={`Next stage for transition ${i + 1} from ${name}`}
                margin="none"
                fullWidth={false}
                sx={{ width: "12rem", flexShrink: 0 }}
                value={e.stage}
                onChange={(ev) => {
                  const next = [...edges];
                  next[i] = { ...e, stage: ev.target.value };
                  setEdges(next);
                }}
              >
                {[...stageNames, "end"].map((n) => (
                  <option key={n}>{n}</option>
                ))}
              </SelectField>
              <TextField
                margin="none"
                label="Transition condition"
                slotProps={{ htmlInput: { "aria-label": `Condition for transition ${i + 1} from ${name}` } }}
                value={e.when ?? ""}
                onChange={(ev) => {
                  const next = [...edges];
                  next[i] = { ...e, when: ev.target.value || undefined };
                  setEdges(next);
                }}
              />
              <Button startIcon={<DeleteOutlined />} color="error" onClick={() => setEdges(edges.filter((_, j) => j !== i))}>
                Remove
              </Button>
            </Stack>
          ))}
          <Button startIcon={<Add />} variant="outlined" onClick={() => setEdges([...edges, { stage: "end", when: "" }])}>
            Add edge
          </Button>
        </>
      )}
    </Panel>
  );
}

function AddName({ label, inputLabel, taken, onAdd }: { label: string; inputLabel: string; taken: string[]; onAdd: (n: string) => void }) {
  const [n, setN] = useState("");
  const ok = /^[a-z0-9][a-z0-9-]*$/.test(n) && !taken.includes(n);
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
      <TextField
        margin="none"
        fullWidth={false}
        sx={{ width: 220 }}
        label={inputLabel}
        slotProps={{ htmlInput: { spellCheck: false } }}
        value={n}
        onChange={(e) => setN(e.target.value)}
      />
      <Button
        startIcon={<Add />}
        variant="outlined"
        disabled={!ok}
        onClick={() => {
          onAdd(n);
          setN("");
        }}
      >
        {label}
      </Button>
    </Stack>
  );
}

function AddStage({ names, onAdd }: { names: string[]; onAdd: (n: string) => void }) {
  return (
    <Panel>
      <Typography variant="h2" gutterBottom>
        New stage
      </Typography>
      <AddName label="Add stage" inputLabel="Stage name" taken={names} onAdd={onAdd} />
    </Panel>
  );
}
