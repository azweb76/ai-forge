export type SchemaNode = {
  $ref?: string;
  type?: string | string[];
  enum?: unknown[];
  const?: unknown;
  properties?: Record<string, SchemaNode>;
  patternProperties?: Record<string, SchemaNode>;
  required?: string[];
  items?: SchemaNode;
  description?: string;
  title?: string;
  default?: unknown;
  examples?: unknown[];
  oneOf?: SchemaNode[];
  anyOf?: SchemaNode[];
  allOf?: SchemaNode[];
  minimum?: number;
  maximum?: number;
  minItems?: number;
  additionalProperties?: boolean | SchemaNode;
  file?: string;
};

function merge(base: SchemaNode, overlay: SchemaNode): SchemaNode {
  return {
    ...base,
    ...overlay,
    properties: { ...base.properties, ...overlay.properties },
    patternProperties: { ...base.patternProperties, ...overlay.patternProperties },
    required: [...new Set([...(base.required ?? []), ...(overlay.required ?? [])])],
  };
}

/** Resolve the schema structure used to present fields. The server validates constraints. */
export function resolveSchema(schemas: Record<string, unknown>, node?: SchemaNode, depth = 0): SchemaNode {
  if (!node || depth > 16) return {};
  const { $ref, allOf, file, ...local } = node;
  const scope = (child: SchemaNode) => ({ ...child, file: child.file ?? file });
  const scopeMap = (map: Record<string, SchemaNode>) =>
    Object.fromEntries(Object.entries(map).map(([key, child]) => [key, scope(child)]));
  if (local.properties) local.properties = scopeMap(local.properties);
  if (local.patternProperties) local.patternProperties = scopeMap(local.patternProperties);
  if (local.items) local.items = scope(local.items);
  if (local.oneOf) local.oneOf = local.oneOf.map(scope);
  if (local.anyOf) local.anyOf = local.anyOf.map(scope);
  if (typeof local.additionalProperties === "object") local.additionalProperties = scope(local.additionalProperties);
  let base: SchemaNode = {};
  if ($ref) {
    const [referenceFile, pointer] = $ref.split("#");
    const targetFile = referenceFile || file;
    let target = targetFile ? schemas[targetFile] : undefined;
    for (const part of (pointer ?? "").split("/").slice(1)) {
      target = (target as Record<string, unknown> | undefined)?.[part.replace(/~1/g, "/").replace(/~0/g, "~")];
    }
    if (target && typeof target === "object") base = resolveSchema(schemas, { ...target, file: targetFile }, depth + 1);
  }
  for (const part of allOf ?? []) base = merge(base, resolveSchema(schemas, scope(part), depth + 1));
  return merge(base, local);
}

export function types(node: SchemaNode): string[] {
  return Array.isArray(node.type) ? node.type : node.type ? [node.type] : [];
}

export function valueType(value: unknown): string {
  return value === null ? "null" : Array.isArray(value) ? "array" : typeof value;
}

export function initialValue(node: SchemaNode): unknown {
  if (node.const !== undefined) return node.const;
  if (node.default !== undefined) return node.default;
  if (node.enum?.length) return node.enum[0];
  switch (types(node).find((type) => type !== "null")) {
    case "object": return {};
    case "array": return [];
    case "boolean": return false;
    case "integer":
    case "number": return node.minimum ?? Math.min(0, node.maximum ?? 0);
    default: return "";
  }
}

export function additionalField(node: SchemaNode, key: string): SchemaNode | undefined {
  const patterns = Object.entries(node.patternProperties ?? {}).filter(([pattern]) => new RegExp(pattern).test(key));
  if (patterns.length) return patterns[0][1];
  if (node.additionalProperties === false) return undefined;
  return typeof node.additionalProperties === "object" ? node.additionalProperties : {};
}
