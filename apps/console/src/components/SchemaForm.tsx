"use client";

import { createContext, useContext, useState } from "react";
import Autocomplete from "@mui/material/Autocomplete";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Stack from "@mui/material/Stack";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import Close from "@mui/icons-material/Close";
import ArrowUpward from "@mui/icons-material/ArrowUpward";
import ArrowDownward from "@mui/icons-material/ArrowDownward";
import { SCHEMAS } from "@/api/schemas.generated";
import type { Schemas } from "@/api/client";
import { SelectField } from "./ui";
import { FieldHelp, FieldHelpRow } from "./FieldHelp";
import { factoryFieldTopic, type HelpTopic } from "@/docs/help";
import type { ChoicesFor, FieldChoices } from "./factoryFieldChoices";
import { actionObject, factoryEntryType, factoryFieldLabel, factoryItemLabel } from "./factoryFieldLabels";
import Add from "@mui/icons-material/Add";

import { additionalField, initialValue, resolveSchema, types, valueType, type SchemaNode as Node } from "./schemaFields";

const resolve = (node?: Node) => resolveSchema(SCHEMAS, node);

/** The root schema of a file kind, or undefined when the spec has none. */
export function rootSchema(file: string | undefined): Node | undefined {
  const schema = file ? SCHEMAS[file] as Node | undefined : undefined;
  return schema ? { ...schema, file } : undefined;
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

type Props = {
  schema: Node;
  value: Record<string, unknown>;
  onChange: (path: Path, value: unknown) => void;
  errors: FieldErrors;
  /** Inherited values of top-level fields (`getFactory?resolved=true`). */
  resolved?: Record<string, Schemas["ResolvedField"]>;
  idPrefix?: string;
  rootFields?: string[];
  ordering: Ordering;
  choicesFor?: ChoicesFor;
};

type Ordering = {
  mapKeys: (path: Path) => string[] | undefined;
  move: (path: Path, key: string | number, direction: -1 | 1) => void;
};

const ReferenceChoices = createContext<ChoicesFor | undefined>(undefined);
const SchemaFile = createContext<string | undefined>(undefined);
const DocumentOrder = createContext<Ordering | null>(null);

/** Render the fields as native controls, with validation still handled by the factory API. */
export default function SchemaForm({ schema, value, onChange, errors, resolved, idPrefix = "f", rootFields, ordering, choicesFor }: Props) {
  return (
    <DocumentOrder.Provider value={ordering}>
      <SchemaFile.Provider value={schema.file}>
        <ReferenceChoices.Provider value={choicesFor}>
          <ObjectFields node={resolve(schema)} value={value} path={[]} onChange={onChange} errors={errors} id={idPrefix}
            inherited={resolved} fields={rootFields} />
        </ReferenceChoices.Provider>
      </SchemaFile.Provider>
    </DocumentOrder.Provider>
  );
}

type Address = { path: Path; onChange: Props["onChange"]; errors: FieldErrors; id: string };

function ObjectFields({ node, value, path, onChange, errors, id, inherited, fields }: Address & {
  node: Node;
  value: unknown;
  inherited?: Props["resolved"];
  fields?: string[];
}) {
  const record = valueType(value) === "object" ? value as Record<string, unknown> : {};
  const properties = Object.entries(node.properties ?? {});
  const known = new Set(properties.map(([key]) => key));
  const ordering = useContext(DocumentOrder);
  const extraKeys = (ordering?.mapKeys(path) ?? Object.keys(record)).filter((key) => !known.has(key));
  const file = useContext(SchemaFile);
  const entryType = factoryEntryType(path);
  const extensionOnly = node.additionalProperties === false;
  const entryLabel = extensionOnly ? "Extension key (x-…)" : entryType ? `${entryType} name` : "Mapping key";
  const orderedMap = typeof node.additionalProperties === "object" && properties.length === 0;
  const [keyDraft, setKeyDraft] = useState("");
  const key = keyDraft.trim();
  const extraNode = additionalField(node, key);
  const canAdd = key && extraNode && !known.has(key) && !Object.hasOwn(record, key)
    && !["__proto__", "constructor", "prototype", "x-forge"].includes(key);
  const showExtras = !fields && (extraKeys.length > 0 || node.additionalProperties !== false ||
    Object.keys(node.patternProperties ?? {}).length > 0);
  return (
    <>
      {properties.filter(([name]) => !fields || fields.includes(name)).map(([name, child]) => (
        <FieldFor key={name} name={factoryFieldLabel(file, [...path, name], name)} node={child} path={[...path, name]} value={record[name]}
          required={node.required?.includes(name) ?? false} onChange={onChange} errors={errors}
          inherited={inherited?.[name]} id={`${id}-${name}`} />
      ))}
      {showExtras ? (
        <Stack spacing={1} sx={{ mt: properties.length ? 2 : 0 }}>
          {extraKeys.map((name, index) => (
            <Box key={name} sx={{ borderLeft: 2, borderColor: "divider", pl: 1.5 }}>
              <Stack direction="row" sx={{ alignItems: "center", justifyContent: "space-between" }}>
                <Typography variant="body2" sx={{ overflowWrap: "anywhere" }}>{name}</Typography>
                <Stack direction="row">
                  {orderedMap && ordering && extraKeys.length > 1 ? (
                    <MoveButtons name={name} first={index === 0} last={index === extraKeys.length - 1}
                      move={(direction) => ordering.move(path, name, direction)} />
                  ) : null}
                  <IconButton size="small" aria-label={`Remove ${name}`} onClick={() => onChange([...path, name], undefined)}>
                    <Close fontSize="small" />
                  </IconButton>
                </Stack>
              </Stack>
              <FieldFor name={entryType ? `${entryType} ${name}` : `Value for ${name}`} node={additionalField(node, name) ?? {}} path={[...path, name]} value={record[name]}
                required onChange={onChange} errors={errors} id={`${id}-extra-${encodeURIComponent(name)}`} />
            </Box>
          ))}
          {node.additionalProperties !== false || Object.keys(node.patternProperties ?? {}).length ? (
            <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
              <TextField id={`${id}-new-key`} label={entryLabel}
                value={keyDraft} onChange={(e) => setKeyDraft(e.target.value)} />
              <Button startIcon={<Add />} size="small" disabled={!canAdd} onClick={() => {
                if (!canAdd) return;
                const schema = resolve(extraNode);
                onChange([...path, key], seed(schema));
                setKeyDraft("");
              }}>Add {extensionOnly ? "extension" : entryType ? actionObject(entryType) : "entry"}</Button>
            </Stack>
          ) : null}
        </Stack>
      ) : null}
    </>
  );
}

const valueLabels: Record<string, string> = {
  string: "Text", number: "Number", integer: "Whole number", boolean: "True or false",
  object: "Named fields", array: "List", null: "Null",
};

function choiceLabel(choice: Node): string {
  if (choice.title) return choice.title;
  if (choice.properties?.file) return "File";
  return types(choice).map((type) => valueLabels[type] ?? type).join(" / ");
}

function seed(node: Node): unknown {
  const variant = [...(node.oneOf ?? []), ...(node.anyOf ?? [])].map(resolve).find((choice) => types(choice).length);
  return initialValue(variant ?? node);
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
  showHelp = true,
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
  showHelp?: boolean;
}) {
  const n = resolve(node);
  const file = useContext(SchemaFile);
  const choicesFor = useContext(ReferenceChoices);
  const description = showHelp ? n.description : undefined;
  const topic = showHelp && description ? factoryFieldTopic(file, path) : undefined;
  const configPath = pointer(path);
  const guidance = { description, topic, configPath: showHelp ? configPath : undefined };
  const reference = choicesFor?.(path, { ...n, $ref: node.$ref });
  const ordering = useContext(DocumentOrder);
  const set = (v: unknown) => onChange(path, v);
  const label = `${name}${required ? " *" : ""}`;
  const inheritedText =
    value === undefined && inherited && inherited.value !== undefined && inherited.value !== null
      ? `Inherits ${typeof inherited.value === "string" ? inherited.value : JSON.stringify(inherited.value)} from ${inherited.from}.`
      : undefined;
  const variants = [...(n.oneOf ?? []), ...(n.anyOf ?? [])].map(resolve).filter((choice) => types(choice).length > 0);
  // A choice without a type constrains the surrounding object, whose fields are already visible.
  const declared = types(n);
  const choices: Node[] = variants.length ? variants : declared.length > 1 ? declared.map((type) => ({ ...n, type })) :
    declared.length || n.enum || n.const !== undefined ? [] : Object.keys(valueLabels).filter((type) => type !== "integer").map((type) => ({ type }));
  const matches = (choice: Node) => types(choice).some((type) => type === valueType(value) ||
    (type === "integer" && valueType(value) === "number"));
  const selection = choices.findIndex(matches);
  const errs = errorsAt(errors, path, false);
  const help = [errs.join(" "), inheritedText].filter(Boolean).join(" ") || undefined;
  const nullableChoice = reference && !reference.custom && !variants.length && declared.length === 2 &&
    declared.includes("string") && declared.includes("null");
  if (reference && !n.enum && n.const === undefined && (nullableChoice || (!choices.length && declared[0] === "string"))) {
    return (
      <FieldHelpRow label={name} {...guidance}>
        <ReferenceField id={id} configPath={configPath} label={label} choices={reference} value={value} nullable={Boolean(nullableChoice)}
          onChange={(next) => set(next === "" ? (required ? "" : undefined) : next)} required={required}
          error={errs.length > 0} help={help} />
      </FieldHelpRow>
    );
  }
  if (choices.length) {
    const selected = choices[selection];
    return (
      <Group label={label} {...guidance} error={errorsAt(errors, path, true).length > 0}>
        <SelectField id={id} label={`${name} format`} value={selection < 0 ? "" : String(selection)}
          helperText={inheritedText}
          onChange={(e) => set(e.target.value === "" ? undefined : initialValue(choices[Number(e.target.value)]))}>
          <option value="" disabled={required}>(not set)</option>
          {choices.map((choice, index) => <option key={index} value={index}>{choiceLabel(choice)}</option>)}
        </SelectField>
        {selected && value !== null ? (
          <FieldFor name={name} node={selected} path={path} value={value} required={required}
            onChange={onChange} errors={errors} inherited={inherited} id={`${id}-value`}
            showHelp={Boolean(selected.description && selected.description !== n.description)} />
        ) : null}
        {(!selected || value === null) && errorsAt(errors, path, true).length ? (
          <Typography color="error.main" variant="body2">{errorsAt(errors, path, true).join(" ")}</Typography>
        ) : null}
      </Group>
    );
  }
  const kind = n.enum || n.const !== undefined ? "enum" : declared[0];
  switch (kind) {
    case "enum":
      return (
        <FieldHelpRow label={name} {...guidance}>
          <SelectField
            id={id}
            name={configPath}
            label={label}
            value={value === undefined ? "" : JSON.stringify(value)}
            onChange={(e) => set(e.target.value === "" ? undefined : JSON.parse(e.target.value))}
            error={errs.length > 0}
            helperText={help}
          >
            <option value="">(not set)</option>
            {(n.enum ?? [n.const]).map((v) => (
              <option key={JSON.stringify(v)} value={JSON.stringify(v)}>
                {v === null ? "null (clear)" : String(v)}
              </option>
            ))}
          </SelectField>
        </FieldHelpRow>
      );
    case "string":
      return (
        <FieldHelpRow label={name} {...guidance}>
          <TextField
            id={id}
            name={configPath}
            label={label}
            value={typeof value === "string" ? value : value === undefined || value === null ? "" : String(value)}
            onChange={(e) => set(e.target.value)}
            error={errs.length > 0}
            helperText={help}
            multiline
            placeholder={n.examples?.length ? String(n.examples[0]) : undefined}
            slotProps={{
              htmlInput: { spellCheck: false },
              input: { endAdornment: !required && value !== undefined ? (
                <IconButton size="small" aria-label={`Unset ${name}`} onClick={() => set(undefined)}>
                  <Close fontSize="small" />
                </IconButton>
              ) : undefined },
            }}
          />
        </FieldHelpRow>
      );
    case "number":
      return (
        <FieldHelpRow label={name} {...guidance}>
          <TextField
            id={id}
            name={configPath}
            label={label}
            type="number"
            value={value === undefined || value === null ? "" : String(value)}
            onChange={(e) => set(e.target.value === "" ? undefined : Number(e.target.value))}
            error={errs.length > 0}
            helperText={help}
            slotProps={{ htmlInput: { min: n.minimum, max: n.maximum, step: types(n).includes("integer") ? 1 : "any" } }}
          />
        </FieldHelpRow>
      );
    case "boolean":
      return (
        <FieldHelpRow label={name} {...guidance}>
          <SelectField
            id={id}
            name={configPath}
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
        </FieldHelpRow>
      );
    case "object":
      return (
        <Group label={label} help={help} {...guidance} error={errs.length > 0}>
          {value === undefined ? (
            <Button startIcon={<Add />} size="small" onClick={() => set({})}>Set {actionObject(name)}</Button>
          ) : (
            <>
              <ObjectFields node={n} value={value} path={path} onChange={onChange} errors={errors} id={id} />
              {!required ? <Button size="small" onClick={() => set(undefined)}>Clear {actionObject(name)}</Button> : null}
            </>
          )}
        </Group>
      );
    case "array": {
      const list = Array.isArray(value) ? value : [];
      const itemLabel = factoryItemLabel(file, path, name);
      return (
        <Group label={label} help={help} {...guidance} error={errs.length > 0}>
          {list.map((entry, i) => (
            <Box key={i} sx={{ borderLeft: 2, borderColor: "divider", pl: 1.5, mb: 1.5 }}>
              <Stack direction="row" sx={{ justifyContent: "flex-end" }}>
                {ordering && list.length > 1 ? (
                  <MoveButtons name={`${itemLabel} ${i + 1}`} first={i === 0} last={i === list.length - 1}
                    move={(direction) => ordering.move(path, i, direction)} />
                ) : null}
                <IconButton size="small" aria-label={`Remove ${actionObject(itemLabel)} ${i + 1}`} onClick={() => set(list.filter((_, j) => j !== i))}>
                  <Close fontSize="small" />
                </IconButton>
              </Stack>
              <FieldFor name={`${itemLabel} ${i + 1}`} node={n.items ?? {}} path={[...path, i]} value={entry} required
                onChange={onChange} errors={errors} id={`${id}-${i}`} />
            </Box>
          ))}
          <Button startIcon={<Add />} size="small" onClick={() => set([...list, seed(resolve(n.items))])}>Add {actionObject(itemLabel)}</Button>
          {value === undefined && !n.minItems ? (
            <Button size="small" onClick={() => set([])}>Set empty list</Button>
          ) : value !== undefined && !required ? (
            <Button size="small" onClick={() => set(undefined)}>Clear {actionObject(name)}</Button>
          ) : null}
        </Group>
      );
    }
    default:
      return null;
  }
}

function ReferenceField({ id, configPath, label, choices, value, onChange, required, nullable, error, help }: {
  id: string;
  configPath: string;
  label: string;
  choices: FieldChoices;
  value: unknown;
  onChange: (value: string | null) => void;
  required: boolean;
  nullable: boolean;
  error: boolean;
  help?: string;
}) {
  const current = typeof value === "string" ? value : "";
  if (choices.custom) {
    return (
      <Autocomplete id={id} freeSolo forcePopupIcon options={choices.values} value={current || null} inputValue={current}
        onChange={(_, next) => onChange(next ?? "")}
        onInputChange={(_, input, reason) => { if (reason === "input") onChange(input); }}
        renderInput={(params) => (
          <TextField {...params} name={configPath} label={label} error={error} helperText={help}
            slotProps={{ ...params.slotProps, htmlInput: { ...params.slotProps.htmlInput, spellCheck: false } }} />
        )}
      />
    );
  }
  const encode = (option: string) => nullable ? JSON.stringify(option) : option;
  return (
    <SelectField id={id} name={configPath} label={label} value={value === null && nullable ? "null" : current ? encode(current) : ""}
      onChange={(e) => onChange(nullable && e.target.value ? JSON.parse(e.target.value) : e.target.value)}
      error={error} helperText={help}>
      <option value="" disabled={required}>{required ? "(choose one)" : "(not set)"}</option>
      {nullable ? <option value="null">Inherit (null)</option> : null}
      {current && !choices.values.includes(current) ? <option value={encode(current)}>{current} (unavailable)</option> : null}
      {choices.values.map((option) => <option key={option} value={encode(option)}>{option}</option>)}
    </SelectField>
  );
}

function MoveButtons({ name, first, last, move }: {
  name: string;
  first: boolean;
  last: boolean;
  move: (direction: -1 | 1) => void;
}) {
  return (
    <>
      <IconButton size="small" aria-label={`Move ${name} up`} disabled={first} onClick={() => move(-1)}>
        <ArrowUpward fontSize="small" />
      </IconButton>
      <IconButton size="small" aria-label={`Move ${name} down`} disabled={last} onClick={() => move(1)}>
        <ArrowDownward fontSize="small" />
      </IconButton>
    </>
  );
}

function Group({ label, help, description, topic, configPath, error, children }: {
  label: string; help?: string; description?: string; topic?: HelpTopic; configPath?: string; error: boolean; children: React.ReactNode;
}) {
  return (
    <Box component="fieldset" sx={{ minWidth: 0, border: 1, borderColor: error ? "error.main" : "divider", borderRadius: 1, px: 2, pt: 0.5, pb: 1, my: 1.5 }}>
      <Typography component="legend" variant="body2" sx={{ px: 0.5, fontWeight: 600 }}>
        {label} <FieldHelp label={label.replace(/ \*$/, "")} description={description} topic={topic} configPath={configPath} />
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
