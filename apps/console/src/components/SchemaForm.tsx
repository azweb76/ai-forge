"use client";

import { useEffect, useState } from "react";
import { parse as parseYaml, stringify as stringifyYaml } from "yaml";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Stack from "@mui/material/Stack";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import Close from "@mui/icons-material/Close";
import { SCHEMAS } from "@/api/schemas.generated";
import type { Schemas } from "@/api/client";
import { SelectField } from "./ui";
import { monospace } from "@/app/theme";
import Add from "@mui/icons-material/Add";

/** A JSON Schema node, as the Open Factory Spec writes them. */
type Node = {
  $ref?: string;
  type?: string | string[];
  enum?: unknown[];
  const?: unknown;
  properties?: Record<string, Node>;
  required?: string[];
  items?: Node;
  description?: string;
  title?: string;
  default?: unknown;
  examples?: unknown[];
  oneOf?: Node[];
  anyOf?: Node[];
  allOf?: Node[];
  minimum?: number;
  maximum?: number;
  additionalProperties?: boolean | Node;
};

/** Follows `$ref`s (`file#/pointer`) through the generated schemas, keeping the outer description. */
export function deref(node: Node | undefined, depth = 0): Node {
  if (!node || depth > 16) return {};
  if (!node.$ref) return node;
  const [file, pointer] = node.$ref.split("#");
  let target: unknown = SCHEMAS[file];
  for (const part of (pointer ?? "").split("/").filter(Boolean)) {
    target = (target as Record<string, unknown> | undefined)?.[part.replace(/~1/g, "/").replace(/~0/g, "~")];
  }
  const { $ref: _ref, ...rest } = node;
  void _ref;
  const inner = deref(target as Node, depth + 1);
  return { ...inner, ...rest, description: rest.description ?? inner.description };
}

/** The root schema of a file kind, or undefined when the spec has none. */
export function rootSchema(file: string | undefined): Node | undefined {
  return file ? (SCHEMAS[file] as Node | undefined) : undefined;
}

function types(n: Node): string[] {
  if (Array.isArray(n.type)) return n.type;
  return n.type ? [n.type] : [];
}

/** How a field is edited. */
function control(n: Node): "enum" | "string" | "number" | "boolean" | "lines" | "object" | "objects" | "yaml" {
  const t = types(n).filter((x) => x !== "null");
  if (n.enum) return "enum";
  if (n.oneOf || n.anyOf) return "yaml";
  if (t.length !== 1) return "yaml";
  switch (t[0]) {
    case "string":
      return "string";
    case "integer":
    case "number":
      return "number";
    case "boolean":
      return "boolean";
    case "array": {
      const item = deref(n.items);
      const it = types(item).filter((x) => x !== "null");
      if (it.length === 1 && it[0] === "string" && !item.enum) return "lines";
      if (it.length === 1 && it[0] === "object" && item.properties && !item.oneOf && !item.anyOf) return "objects";
      return "yaml";
    }
    case "object":
      return n.properties && Object.keys(n.properties).length && !n.oneOf ? "object" : "yaml";
    default:
      return "yaml";
  }
}

export type Path = (string | number)[];

/** The field errors from a 422, keyed by JSON pointer. */
export type FieldErrors = Map<string, string[]>;

export function fieldErrors(diags: Schemas["Diagnostic"][] | undefined, file: string): FieldErrors {
  const out: FieldErrors = new Map();
  for (const d of diags ?? []) {
    if (d.severity !== "error" || !d.pointer || (d.file && d.file !== file)) continue;
    out.set(d.pointer, [...(out.get(d.pointer) ?? []), d.message]);
  }
  return out;
}

function pointer(path: Path): string {
  return path.length ? `/${path.map((p) => String(p).replace(/~/g, "~0").replace(/\//g, "~1")).join("/")}` : "";
}

/** The errors at `path` or, for a field edited as one block, under it. */
function errorsAt(errors: FieldErrors, path: Path, deep: boolean): string[] {
  const p = pointer(path);
  const out: string[] = [];
  for (const [k, v] of errors) if (k === p || (deep && k.startsWith(`${p}/`))) out.push(...v);
  return out;
}

function firstSentence(s?: string): string | undefined {
  if (!s) return undefined;
  const m = s.match(/^.*?[.!?](\s|$)/);
  return (m ? m[0] : s).trim();
}

type Props = {
  schema: Node;
  value: Record<string, unknown>;
  onChange: (path: Path, value: unknown) => void;
  errors: FieldErrors;
  /** Inherited values of top-level fields (`getFactory?resolved=true`). */
  resolved?: Record<string, Schemas["ResolvedField"]>;
  idPrefix?: string;
};

/** A form rendered from a JSON Schema: one field per property, nested objects as groups, lists of
 * objects as repeated groups, and anything the form cannot express (a choice of shapes, a map) as
 * a small YAML box. Leaving a field empty removes the key, so the value is inherited. */
export default function SchemaForm({ schema, value, onChange, errors, resolved, idPrefix = "f" }: Props) {
  const root = deref(schema);
  const props = root.properties ?? {};
  return (
    <Box>
      {Object.entries(props).map(([name, n]) => (
        <FieldFor
          key={name}
          name={name}
          node={n}
          path={[name]}
          value={value[name]}
          required={root.required?.includes(name) ?? false}
          onChange={onChange}
          errors={errors}
          inherited={resolved?.[name]}
          id={`${idPrefix}-${name}`}
        />
      ))}
    </Box>
  );
}

function FieldFor({
  name,
  node,
  path,
  value,
  required,
  onChange,
  errors,
  inherited,
  id,
}: {
  name: string;
  node: Node;
  path: Path;
  value: unknown;
  required: boolean;
  onChange: (path: Path, value: unknown) => void;
  errors: FieldErrors;
  inherited?: Schemas["ResolvedField"];
  id: string;
}) {
  const n = deref(node);
  const kind = control(n);
  const errs = errorsAt(errors, path, kind === "yaml" || kind === "lines");
  const set = (v: unknown) => onChange(path, v);
  const label = `${name}${required ? " *" : ""}`;
  const inheritedText =
    value === undefined && inherited && inherited.value !== undefined && inherited.value !== null
      ? `Inherits ${typeof inherited.value === "string" ? inherited.value : JSON.stringify(inherited.value)} from ${inherited.from}.`
      : undefined;
  const help = [errs.join(" "), inheritedText, firstSentence(n.description)].filter(Boolean).join(" ") || undefined;
  switch (kind) {
    case "enum":
      return (
        <SelectField
          id={id}
          label={label}
          value={value === undefined ? "" : JSON.stringify(value)}
          onChange={(e) => set(e.target.value === "" ? undefined : JSON.parse(e.target.value))}
          error={errs.length > 0}
          helperText={help}
        >
          <option value="">(not set)</option>
          {(n.enum ?? []).map((v) => (
            <option key={JSON.stringify(v)} value={JSON.stringify(v)}>
              {v === null ? "null (clear)" : String(v)}
            </option>
          ))}
        </SelectField>
      );
    case "string":
      return (
        <TextField
          id={id}
          label={label}
          value={typeof value === "string" ? value : value === undefined || value === null ? "" : String(value)}
          onChange={(e) => set(e.target.value === "" ? undefined : e.target.value)}
          error={errs.length > 0}
          helperText={help}
          multiline={typeof value === "string" && (value.length > 80 || value.includes("\n"))}
          placeholder={n.examples?.length ? String(n.examples[0]) : undefined}
          slotProps={{ htmlInput: { spellCheck: false } }}
        />
      );
    case "number":
      return (
        <TextField
          id={id}
          label={label}
          type="number"
          value={value === undefined || value === null ? "" : String(value)}
          onChange={(e) => set(e.target.value === "" ? undefined : Number(e.target.value))}
          error={errs.length > 0}
          helperText={help}
          slotProps={{ htmlInput: { min: n.minimum, max: n.maximum, step: types(n).includes("integer") ? 1 : "any" } }}
        />
      );
    case "boolean":
      return (
        <SelectField
          id={id}
          label={label}
          value={value === undefined ? "" : String(value)}
          onChange={(e) => set(e.target.value === "" ? undefined : e.target.value === "true")}
          error={errs.length > 0}
          helperText={help}
        >
          <option value="">(not set)</option>
          <option value="true">true</option>
          <option value="false">false</option>
        </SelectField>
      );
    case "lines":
      return (
        <LinesField id={id} label={label} value={value} onChange={set} error={errs.length > 0} help={help ? `${help} One per line.` : "One per line."} />
      );
    case "object":
      return (
        <Group label={name} help={help} error={errs.length > 0}>
          {Object.entries(n.properties ?? {}).map(([k, child]) => (
            <FieldFor
              key={k}
              name={k}
              node={child}
              path={[...path, k]}
              value={(value as Record<string, unknown> | undefined)?.[k]}
              required={n.required?.includes(k) ?? false}
              onChange={onChange}
              errors={errors}
              id={`${id}-${k}`}
            />
          ))}
        </Group>
      );
    case "objects": {
      const list = Array.isArray(value) ? (value as Record<string, unknown>[]) : [];
      const item = deref(n.items);
      return (
        <Group label={name} help={help} error={errs.length > 0}>
          {list.map((entry, i) => (
            <Box key={i} sx={{ borderLeft: 2, borderColor: "divider", pl: 1.5, mb: 1.5 }}>
              <Stack direction="row" sx={{ alignItems: "center", justifyContent: "space-between" }}>
                <Typography variant="body2" color="text.secondary">
                  {name} {i + 1}
                </Typography>
                <IconButton size="small" aria-label={`Remove ${name} ${i + 1}`} onClick={() => set(list.filter((_, j) => j !== i))}>
                  <Close fontSize="small" />
                </IconButton>
              </Stack>
              {Object.entries(item.properties ?? {}).map(([k, child]) => (
                <FieldFor
                  key={k}
                  name={k}
                  node={child}
                  path={[...path, i, k]}
                  value={entry?.[k]}
                  required={item.required?.includes(k) ?? false}
                  onChange={onChange}
                  errors={errors}
                  id={`${id}-${i}-${k}`}
                />
              ))}
            </Box>
          ))}
          <Button startIcon={<Add />} size="small" onClick={() => set([...list, {}])}>
            Add {name}
          </Button>
        </Group>
      );
    }
    default:
      return <YamlField id={id} label={label} value={value} onChange={set} error={errs.length > 0} help={help} />;
  }
}

function Group({ label, help, error, children }: { label: string; help?: string; error: boolean; children: React.ReactNode }) {
  return (
    <Box component="fieldset" sx={{ border: 1, borderColor: error ? "error.main" : "divider", borderRadius: 1, px: 2, pt: 0.5, pb: 1, my: 1.5 }}>
      <Typography component="legend" variant="body2" sx={{ px: 0.5, fontWeight: 600 }}>
        {label}
      </Typography>
      {help ? (
        <Typography variant="body2" color={error ? "error.main" : "text.secondary"} sx={{ mb: 1 }}>
          {help}
        </Typography>
      ) : null}
      {children}
    </Box>
  );
}

/** A list of strings, one per line. */
function LinesField({ id, label, value, onChange, error, help }: { id: string; label: string; value: unknown; onChange: (v: unknown) => void; error: boolean; help?: string }) {
  const text = Array.isArray(value) ? value.join("\n") : "";
  const [local, setLocal] = useState(text);
  useEffect(() => setLocal(text), [text]);
  return (
    <TextField
      id={id}
      label={label}
      multiline
      minRows={1}
      value={local}
      onChange={(e) => setLocal(e.target.value)}
      onBlur={() => {
        const lines = local.split("\n").map((l) => l.trim()).filter(Boolean);
        onChange(lines.length || Array.isArray(value) ? lines : undefined);
      }}
      error={error}
      helperText={help}
      slotProps={{ htmlInput: { spellCheck: false } }}
    />
  );
}

/** A value the form cannot lay out, edited as a small YAML block. */
function YamlField({ id, label, value, onChange, error, help }: { id: string; label: string; value: unknown; onChange: (v: unknown) => void; error: boolean; help?: string }) {
  const text = value === undefined ? "" : stringifyYaml(value).trimEnd();
  const [local, setLocal] = useState(text);
  const [bad, setBad] = useState<string | null>(null);
  useEffect(() => setLocal(text), [text]);
  return (
    <TextField
      id={id}
      label={`${label} (YAML)`}
      multiline
      minRows={2}
      value={local}
      onChange={(e) => setLocal(e.target.value)}
      onBlur={() => {
        if (local.trim() === "") {
          setBad(null);
          onChange(undefined);
          return;
        }
        try {
          onChange(parseYaml(local));
          setBad(null);
        } catch (e) {
          setBad(e instanceof Error ? e.message.split("\n")[0] : "Not YAML.");
        }
      }}
      error={error || bad !== null}
      helperText={bad ?? help}
      sx={{ "& textarea": { fontFamily: monospace, fontSize: "0.85rem" } }}
      slotProps={{ htmlInput: { spellCheck: false } }}
    />
  );
}
