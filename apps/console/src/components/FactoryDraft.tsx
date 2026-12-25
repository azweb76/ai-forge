"use client";

import { useId, useState, type FormEvent } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import AutoAwesomeOutlined from "@mui/icons-material/AutoAwesomeOutlined";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import { Diagnostics, Field, Hint, Notice, Pre, SelectField } from "./ui";

type Draft = Schemas["FactoryDraft"];

export default function FactoryDraft({
  api, factory, workers, onApplied,
}: {
  api: Client;
  factory?: string;
  workers?: string[];
  onApplied: (factory: string) => Promise<void>;
}) {
  const titleId = useId();
  const [open, setOpen] = useState(false);
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [skill, setSkill] = useState("");
  const [worker, setWorker] = useState("");
  const [intent, setIntent] = useState("");
  const [draft, setDraft] = useState<Draft | null>(null);
  const [busy, setBusy] = useState<"generate" | "apply" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const create = factory === undefined;
  const skillOnly = workers !== undefined;
  const label = create ? "Create with AI" : skillOnly ? "Draft skill with AI" : "Edit with AI";
  const factoryId = factory ?? id.trim();
  const scope = skillOnly
    ? `${worker ? `workers/${worker}/` : ""}skills/${skill.trim()}`
    : undefined;
  const fieldsValid = (!create || (/^[a-z0-9][a-z0-9-]{0,39}$/.test(factoryId) && Boolean(name.trim())))
    && (!skillOnly || /^[a-zA-Z0-9_-]+(?:\/[a-zA-Z0-9_-]+)*$/.test(skill.trim()));

  function close() {
    if (busy) return;
    setOpen(false);
    setDraft(null);
    setError(null);
    setIntent("");
    setSaved(false);
  }

  async function generate(event: FormEvent) {
    event.preventDefault();
    if (!fieldsValid || !intent.trim() || busy) return;
    setBusy("generate");
    setError(null);
    try {
      const { data, error } = await api.POST("/factory-drafts", {
        body: { factory: factoryId, name: create ? name.trim() : undefined, intent: intent.trim(), scope, previousDraft: draft?.id },
      });
      if (!data) {
        setError(describe(error));
        return;
      }
      setDraft(data);
      setIntent("");
    } catch (error) {
      setError(describe(error));
    } finally {
      setBusy(null);
    }
  }

  async function apply() {
    if (!draft?.valid || draft.mode !== "apply" || !draft.patch || busy) return;
    setBusy("apply");
    setError(null);
    try {
      const { data, error } = await api.POST("/factory-drafts/{draft}/apply", { params: { path: { draft: draft.id } } });
      if (!data) {
        setError(describe(error));
        return;
      }
      setDraft(null);
      setSaved(true);
      await onApplied(data.factory);
    } catch (error) {
      setError(describe(error));
    } finally {
      setBusy(null);
    }
  }

  function download() {
    if (!draft?.valid || !draft.patch) return;
    const url = URL.createObjectURL(new Blob([draft.patch], { type: "text/x-diff" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = `${draft.factory}-draft.patch`;
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  return (
    <>
      <Button startIcon={<AutoAwesomeOutlined />} onClick={() => setOpen(true)}>{label}</Button>
      <Dialog open={open} onClose={close} fullWidth maxWidth="md" aria-labelledby={titleId}>
        <DialogTitle id={titleId}>{label}</DialogTitle>
        <DialogContent dividers>
          {saved ? <Notice tone="good">The reviewed factory files were saved.</Notice> : (
            <>
              <Box component="form" onSubmit={generate}>
                <Stack spacing={2}>
                  {create ? (
                    <Stack spacing={2} direction={{ xs: "column", sm: "row" }}>
                      <Field label="Factory ID" value={id} onChange={(e) => setId(e.target.value)} disabled={Boolean(draft) || Boolean(busy)} required />
                      <Field label="Factory name" value={name} onChange={(e) => setName(e.target.value)} disabled={Boolean(draft) || Boolean(busy)} required />
                    </Stack>
                  ) : null}
                  {skillOnly ? (
                    <Stack spacing={2} direction={{ xs: "column", sm: "row" }}>
                      <Field label="Skill name" value={skill} onChange={(e) => setSkill(e.target.value)} disabled={Boolean(draft) || Boolean(busy)} required />
                      <SelectField label="Scope" value={worker} onChange={(e) => setWorker(e.target.value)} disabled={Boolean(draft) || Boolean(busy)}>
                        <option value="">Factory-wide</option>
                        {workers.map((worker) => <option key={worker} value={worker}>{worker}</option>)}
                      </SelectField>
                    </Stack>
                  ) : null}
                  <Field label={draft ? "Refinement" : "What should the factory do?"} rows={3} value={intent}
                    onChange={(e) => setIntent(e.target.value)} disabled={Boolean(busy)} fullWidth required />
                  <Stack direction="row" spacing={1}>
                    <Button type="submit" variant="outlined" disabled={!fieldsValid || !intent.trim() || Boolean(busy)}>
                      {busy === "generate" ? "Generating…" : draft ? "Revise draft" : "Generate draft"}
                    </Button>
                    {draft ? <Button disabled={Boolean(busy)} onClick={() => { setDraft(null); setError(null); }}>Start over</Button> : null}
                  </Stack>
                </Stack>
              </Box>
              {draft ? (
                <Box sx={{ mt: 3 }}>
                  <Typography variant="h3">Review changes</Typography>
                  <Hint>{draft.mode === "patch" ? "Download and apply this patch in the factory directory." : "Apply this exact revision to save the factory files."}</Hint>
                  <Diagnostics items={draft.diagnostics.filter((diagnostic) => diagnostic.severity !== "note")} />
                  {draft.stages.length ? (
                    <>
                      <Typography variant="subtitle2">Stages</Typography>
                      <Box component="ul" sx={{ mt: 0 }}>
                        {draft.stages.map((stage) => (
                          <li key={stage.name}>{stage.name} · {stage.worker} → {stage.to.join(", ")}
                            {stage.gates.length ? ` · Gates ${stage.gates.join(", ")}` : ""}</li>
                        ))}
                      </Box>
                    </>
                  ) : null}
                  {draft.skills.length ? (
                    <>
                      <Typography variant="subtitle2">Skill scope</Typography>
                      <Box component="ul" sx={{ mt: 0 }}>
                        {draft.skills.map((entry) => <li key={entry.resource}>{entry.resource} · {entry.workers.join(", ") || "No workers"}</li>)}
                      </Box>
                    </>
                  ) : null}
                  {draft.patch ? <Pre aria-label="Proposed factory patch">{draft.patch}</Pre> : <Hint>The draft has no file changes.</Hint>}
                </Box>
              ) : null}
            </>
          )}
          {error ? <Notice tone="bad">{error}</Notice> : null}
        </DialogContent>
        <DialogActions>
          <Button onClick={close} disabled={Boolean(busy)}>{saved ? "Done" : "Close"}</Button>
          {draft?.mode === "patch" ? (
            <Button variant="contained" onClick={download} disabled={!draft.valid || !draft.patch || Boolean(busy)}>Download patch</Button>
          ) : null}
          {draft?.mode === "apply" ? (
            <Button variant="contained" onClick={() => void apply()} disabled={!draft.valid || !draft.patch || Boolean(busy)}>
              {busy === "apply" ? "Applying…" : "Apply draft"}
            </Button>
          ) : null}
        </DialogActions>
      </Dialog>
    </>
  );
}
