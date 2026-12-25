/** Display labels only. The editor still addresses each field by its spec path. */
const LABELS: Record<string, string> = {
  allowedHosts: "Allowed network hosts",
  arch: "CPU architecture",
  args: "Command arguments",
  auth: "Authentication",
  authMode: "Webhook authentication method",
  aws: "AWS identity",
  blueprint: "Workflow blueprint",
  capabilities: "Runner capabilities",
  cloudProviders: "Cloud identities",
  codeForge: "Repository host",
  codeForges: "Repository hosts",
  command: "Server command",
  computerUse: "Computer use",
  configurations: "Benchmark configurations",
  correctnessScorer: "Correctness scorer settings",
  cron: "Cron schedule (UTC)",
  deferred: "Check out only when requested",
  deliveryIdHeader: "Delivery ID header",
  deniedHosts: "Blocked network hosts",
  displayName: "Display name",
  dockerImage: "Docker image",
  env: "Environment variables",
  event: "Event type",
  file: "Prompt file path",
  filter: "Event filters",
  gates: "Approval gates",
  gcp: "Google Cloud identity",
  harness: "Agent harness",
  headers: "HTTP headers",
  inputs: "Stage inputs",
  instanceShape: "Runner resources",
  labels: "Score labels",
  linux: "Linux settings",
  mac: "macOS settings",
  mcpServers: "MCP servers",
  memoryGb: "Memory (GB)",
  networkPolicy: "Network access policy",
  os: "Operating system",
  output: "Score output",
  outputs: "Stage outputs",
  owner: "Repository owner",
  passingScore: "Passing score",
  platform: "Runner platform",
  prompt: "Prompt instructions",
  provider: "Event provider",
  reasoningLevel: "Reasoning level",
  ref: "Commit SHA",
  registryCredentialSecretName: "Registry credential secret name",
  repo: "Repository name",
  requiredRepos: "Required repositories",
  roleArn: "IAM role ARN",
  samplingRate: "Scoring sample rate",
  schemaVersion: "Spec version",
  scopeMode: "Scope mode",
  scorerDefaults: "Scorer defaults",
  secretName: "Secret name",
  secrets: "Secret names",
  serviceAccountEmail: "Service account email",
  setupCommands: "Setup commands",
  signatureScheme: "Webhook signature scheme",
  source: "Credential source",
  spawnableBy: "Workers allowed to start this worker",
  stage: "Target stage",
  stages: "Blueprint stages",
  start: "Workflow entry",
  startingRepoRefs: "Pinned repository commits",
  successCriteria: "Success criteria",
  tasks: "Benchmark tasks",
  triggers: "Automation triggers",
  url: "Server URL",
  vcpus: "Virtual CPUs",
  when: "Transition condition",
  workerDefaults: "Worker defaults",
  workerRole: "Worker role",
  workloadIdentityFederationPoolId: "Workload identity pool ID",
  workloadIdentityFederationProviderId: "Workload identity provider ID",
};

const ITEMS: Record<string, string> = {
  allowedHosts: "Allowed host",
  args: "Argument",
  codeForges: "Repository host",
  configurations: "Benchmark configuration",
  deniedHosts: "Blocked host",
  integrations: "Integration",
  labels: "Score label",
  repositories: "Repository",
  requiredRepos: "Required repository",
  secrets: "Secret name",
  setupCommands: "Setup command",
  spawnableBy: "Allowed worker",
  stages: "Stage",
  startingRepoRefs: "Pinned repository commit",
  tags: "Tag",
  tasks: "Benchmark task",
  to: "Transition",
  triggers: "Trigger",
  workers: "Worker",
};

const ENTRY_TYPES: Record<string, string> = {
  env: "Environment variable",
  filter: "Event filter",
  gates: "Approval gate",
  headers: "HTTP header",
  mcpServers: "MCP server",
  stages: "Stage",
};

export function factoryFieldLabel(file: string | undefined, path: (string | number)[], key: string): string {
  const parent = path.at(-2);
  const collection = path.at(-3);
  if (key === "name") {
    if (collection === "repositories" || collection === "requiredRepos") return "Repository name";
    if (collection === "configurations") return "Configuration name";
    if (parent === "schedule") return "Schedule name";
    if (path.length === 1) {
      if (file === "factory.schema.json") return "Factory name";
      if (file === "scorer.schema.json") return "Scorer name";
      if (file === "benchmark-suite.schema.json") return "Benchmark suite name";
      if (file === "skill") return "Skill name";
    }
  }
  if (key === "worker" && file === "factory.schema.json") return path.length === 2 ? "Foreman worker" : "Stage worker";
  if (key === "worker" && file === "automation.schema.json") return "Target worker";
  if (key === "stage" && file === "benchmark-suite.schema.json") return "Stage to benchmark";
  if (key === "model") return parent === "harness" ? "Harness model" : "Model";
  if (key === "type" && parent === "harness") return "Harness type";
  if (key === "type" && collection === "integrations") return "Integration provider";
  if (key === "value" && collection === "labels") return "Score label value";
  if (key === "to") return parent === "start" ? "First stage" : "Next stage";
  if (key === "prompt" && collection === "gates") return "Approval question";
  if (key === "outputs" && collection === "gates") return "Expected answers";
  if (key === "title" && file === "benchmark-task.schema.json") return "Benchmark task title";
  return Object.hasOwn(LABELS, key) ? LABELS[key] : humanize(key);
}

export function factoryItemLabel(file: string | undefined, path: (string | number)[], fallback: string): string {
  const key = path.at(-1);
  if (key === "workers" && file === "benchmark-suite.schema.json") return "Worker override";
  return typeof key === "string" && Object.hasOwn(ITEMS, key) ? ITEMS[key] : fallback;
}

export function factoryEntryType(path: (string | number)[]): string | undefined {
  const key = path.at(-1);
  return typeof key === "string" && Object.hasOwn(ENTRY_TYPES, key) ? ENTRY_TYPES[key] : undefined;
}

export function actionObject(label: string): string {
  return label.replace(/^[A-Z](?=[a-z])/, (first) => first.toLowerCase());
}

function humanize(key: string): string {
  const text = key.replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/[-_]+/g, " ");
  return text.charAt(0).toUpperCase() + text.slice(1).toLowerCase();
}
