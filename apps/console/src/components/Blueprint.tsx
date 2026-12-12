"use client";

import { useCallback, useEffect, useState } from "react";
import YAML from "yaml";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { loadFactory } from "./Factory";
import { at, Diagnostics, Notice } from "./ui";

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
  if (!view || !bp) return <p className="muted">Loading…</p>;
  if (!view.factory) {
    return (
      <Notice tone="warn">
        There is no <code>factory.yaml</code> yet. <a href={at(session.factory, "/setup")}>Set up the factory</a> first.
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
      <h1>Blueprint</h1>
      <section className="panel">
        <div className="row">
          <button aria-pressed={mode === "form"} onClick={() => {
            try {
              setBp((YAML.parse(raw) as BlueprintDoc) ?? {});
              setMode("form");
            } catch (e) {
              setError(describe(e, "The YAML does not parse."));
            }
          }}>
            Stages
          </button>
          <button aria-pressed={mode === "yaml"} onClick={() => setMode("yaml")}>
            YAML
          </button>
          <span className="muted">
            Saving from the stage form rewrites the blueprint block without its comments; the YAML view keeps them.
          </span>
        </div>
      </section>
      {mode === "yaml" ? (
        <section className="panel">
          <label htmlFor="blueprint-yaml">The <code>blueprint:</code> mapping of factory.yaml</label>
          <textarea id="blueprint-yaml" spellCheck={false} value={raw} onChange={(e) => setRaw(e.target.value)} style={{ minHeight: "30rem" }} />
        </section>
      ) : (
        <>
          <section className="panel">
            <div className="grid2">
              <div>
                <label htmlFor="bp-worker">Foreman (drives the root scope)</label>
                <select id="bp-worker" value={bp.worker ?? ""} onChange={(e) => update({ ...bp, worker: e.target.value })}>
                  <option value="" />
                  {workers.map((w) => (
                    <option key={w}>{w}</option>
                  ))}
                </select>
              </div>
              <div>
                <label htmlFor="bp-start">First stage</label>
                {typeof bp.start?.to === "string" || bp.start?.to === undefined ? (
                  <select
                    id="bp-start"
                    value={(bp.start?.to as string) ?? ""}
                    onChange={(e) => update({ ...bp, start: { ...(bp.start ?? {}), to: e.target.value } })}
                  >
                    <option value="" />
                    {names.map((n) => (
                      <option key={n}>{n}</option>
                    ))}
                  </select>
                ) : (
                  <p className="muted">Conditional entry; edit it in the YAML view.</p>
                )}
              </div>
            </div>
          </section>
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
      <section className="panel">
        <p className="row">
          <button className="primary" onClick={save}>
            Save blueprint
          </button>
          <span className="muted">Forge validates the whole tree first; an edit that adds errors is refused.</span>
        </p>
        {saved ? (
          <Notice tone="good">
            Saved the blueprint in <code>{saved.file}</code>.
            <Diagnostics items={saved.report.diagnostics.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
        {problem?.status === 412 ? (
          <Notice tone="warn">
            factory.yaml changed since this page loaded, so nothing was saved.{" "}
            <button onClick={() => void load()}>Load the version on disk</button>
          </Notice>
        ) : problem ? (
          <Notice tone="bad">
            <p>{problem.p.detail ?? "The blueprint was not saved."}</p>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </section>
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
    <div>
      <label htmlFor={id(k)}>{label}</label>
      <input id={id(k)} value={(stage[k] as string) ?? ""} onChange={(e) => onChange({ ...stage, [k]: e.target.value || undefined })} />
    </div>
  );
  const promptFile = stage.prompt?.file;
  return (
    <section className="panel" aria-label={`Stage ${name}`}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <h2>{name}</h2>
        <button onClick={onRemove}>Remove stage</button>
      </div>
      <div className="grid2">
        <div>
          <label htmlFor={id("worker")}>Worker</label>
          <select id={id("worker")} value={stage.worker ?? ""} onChange={(e) => onChange({ ...stage, worker: e.target.value || undefined })}>
            <option value="" />
            {workers.map((w) => (
              <option key={w}>{w}</option>
            ))}
          </select>
        </div>
        <div>
          <label htmlFor={id("prompt")}>Prompt file</label>
          <div className="row">
            <input
              id={id("prompt")}
              style={{ flex: 1, width: "auto" }}
              value={promptFile ?? ""}
              onChange={(e) => onChange({ ...stage, prompt: { ...(stage.prompt ?? {}), file: e.target.value } })}
            />
            {promptFile ? <a href={at(factory, `/factory/prompts/${promptFile}`)}>Edit prompt</a> : null}
          </div>
        </div>
        {text("description", "Description")}
        {text("inputs", "Inputs")}
        {text("outputs", "Outputs")}
      </div>
      {stage.stages ? <p className="muted">This stage has nested stages; edit them in the YAML view.</p> : null}
      <h3>Gates</h3>
      {Object.entries(gates).map(([g, gate]) => (
        <div key={g} className="grid2" style={{ marginBottom: "0.5rem" }}>
          <div>
            <label htmlFor={id(`gate-${g}-prompt`)}>
              Gate <code>{g}</code>: question for the person
            </label>
            <input
              id={id(`gate-${g}-prompt`)}
              value={gate.prompt ?? ""}
              onChange={(e) => onChange({ ...stage, gates: { ...gates, [g]: { ...gate, prompt: e.target.value } } })}
            />
          </div>
          <div>
            <label htmlFor={id(`gate-${g}-outputs`)}>Expected answers</label>
            <div className="row">
              <input
                id={id(`gate-${g}-outputs`)}
                style={{ flex: 1, width: "auto" }}
                value={gate.outputs ?? ""}
                onChange={(e) => onChange({ ...stage, gates: { ...gates, [g]: { ...gate, outputs: e.target.value } } })}
              />
              <button
                onClick={() => {
                  const next = { ...gates };
                  delete next[g];
                  onChange({ ...stage, gates: Object.keys(next).length ? next : undefined });
                }}
              >
                Remove
              </button>
            </div>
          </div>
        </div>
      ))}
      <AddName
        label="Add gate"
        taken={Object.keys(gates)}
        onAdd={(g) => onChange({ ...stage, gates: { ...gates, [g]: { prompt: "", outputs: "" } } })}
      />
      <h3>Next</h3>
      {edges === null ? (
        <p className="muted">These edges are not a list; edit them in the YAML view.</p>
      ) : (
        <>
          {edges.map((e, i) => (
            <div key={i} className="row" style={{ marginBottom: "0.4rem" }}>
              <select
                aria-label={`${name} edge ${i + 1} target`}
                style={{ width: "12rem" }}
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
              </select>
              <input
                aria-label={`${name} edge ${i + 1} condition`}
                style={{ flex: 1, width: "auto" }}
                placeholder="when"
                value={e.when ?? ""}
                onChange={(ev) => {
                  const next = [...edges];
                  next[i] = { ...e, when: ev.target.value || undefined };
                  setEdges(next);
                }}
              />
              <button onClick={() => setEdges(edges.filter((_, j) => j !== i))}>Remove</button>
            </div>
          ))}
          <button onClick={() => setEdges([...edges, { stage: "end", when: "" }])}>Add edge</button>
        </>
      )}
    </section>
  );
}

function AddName({ label, taken, onAdd }: { label: string; taken: string[]; onAdd: (n: string) => void }) {
  const [n, setN] = useState("");
  const ok = /^[a-z0-9][a-z0-9-]*$/.test(n) && !taken.includes(n);
  return (
    <div className="row">
      <input aria-label={`${label} name`} style={{ maxWidth: 220 }} value={n} onChange={(e) => setN(e.target.value)} />
      <button
        disabled={!ok}
        onClick={() => {
          onAdd(n);
          setN("");
        }}
      >
        {label}
      </button>
    </div>
  );
}

function AddStage({ names, onAdd }: { names: string[]; onAdd: (n: string) => void }) {
  return (
    <section className="panel">
      <h2>New stage</h2>
      <AddName label="Add stage" taken={names} onAdd={onAdd} />
    </section>
  );
}
