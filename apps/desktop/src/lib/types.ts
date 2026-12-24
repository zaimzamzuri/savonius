// What the engine sends. The names are the engine's own.

export type Mode = "instant" | "smart" | "coding" | "deep-work" | "consensus";
export type RunStatus =
  | "CREATED" | "PLANNING" | "RUNNING" | "PAUSED" | "WAITING_FOR_APPROVAL" | "WAITING_FOR_QUOTA" | "INTERRUPTED"
  | "COMPLETED" | "PARTIALLY_COMPLETED" | "FAILED" | "CANCELLED";
export type TaskStatus =
  | "CREATED" | "PLANNED" | "QUEUED" | "RUNNING" | "WAITING_FOR_TOOL" | "WAITING_FOR_APPROVAL" | "WAITING_FOR_QUOTA"
  | "VALIDATING" | "BLOCKED" | "COMPLETED" | "PARTIALLY_COMPLETED" | "FAILED" | "CANCELLED";
export type ExecutionStatus =
  | "REQUESTED" | "APPROVAL_PENDING" | "APPROVED" | "RUNNING" | "SUCCEEDED" | "FAILED" | "DENIED" | "CANCELLED" | "OUTCOME_UNKNOWN";

export interface Usage {
  input_tokens?: number;
  output_tokens?: number;
  reasoning_tokens?: number;
  cached_tokens?: number;
  request_units?: number;
  cost_usd?: number;
}
export type Part =
  | { type: "text"; text: string }
  | { type: "image" | "audio"; mime: string; data: string }
  | { type: "file"; name: string; mime: string; data: string };
export interface ToolCall {
  id: string;
  name: string;
  arguments: string;
}
export interface Message {
  role: "system" | "user" | "assistant" | "tool";
  parts: Part[];
  tool_calls?: ToolCall[];
  tool_call_id?: string;
  tool_name?: string;
}
export interface Stored extends Message {
  n: number;
  id: string;
  conversation_id: string;
  run_id: string | null;
  route_id: string | null;
  route_label: string | null;
  usage: Usage | null;
  status: "complete" | "partial" | "failed";
  simulated: boolean;
  created_at: number;
}

export interface Conversation {
  id: string;
  project_id: string | null;
  title: string;
  mode: Mode;
  route_id: string | null;
  pinned: boolean;
  archived: boolean;
  created_at: number;
  updated_at: number;
  run_status?: RunStatus | null;
}
export interface RunOptions {
  route_id?: string | null;
  effort?: string | null;
  harder?: boolean;
  not_again?: string[];
  no_tools?: boolean;
  requests?: number;
  resume_at?: number | null;
}
export interface Run {
  id: string;
  conversation_id: string | null;
  project_id: string | null;
  mode: Mode;
  status: RunStatus;
  objective: string;
  options: RunOptions;
  result: Record<string, unknown> | null;
  error: string | null;
  created_at: number;
  started_at: number | null;
  completed_at: number | null;
  updated_at: number;
}
/** How a tool call of a conversation ended. */
export interface Step {
  id: string;
  run_id: string | null;
  task_id: string | null;
  call_id: string;
  tool: string;
  status: ExecutionStatus;
  summary: string | null;
  error: string | null;
  duration_ms: number | null;
  changed_files: boolean;
  undone: boolean;
}
export interface OpenConversation {
  conversation: Conversation;
  messages: Stored[];
  runs: Run[];
  steps: Step[];
  /** What tools brought back, by run. */
  pictures: Artifact[];
  more: boolean;
}
export interface Task {
  id: string;
  run_id: string;
  parent_task_id: string | null;
  key: string;
  role: string;
  title: string;
  objective: string;
  depth: number;
  status: TaskStatus;
  spec: { done_when: string[]; files: string[]; writes: boolean };
  output: { report: string; route: string; lineage: string; files: string[]; model_calls: number; tool_calls: number; limited: string | null } | null;
  error: string | null;
  attempts: number;
  created_at: number;
  started_at: number | null;
  completed_at: number | null;
  depends_on: [string, boolean][];
}
export interface Execution {
  id: string;
  task_id: string | null;
  call_id: string;
  tool: string;
  side_effect: string;
  arguments: Record<string, unknown> | null;
  status: ExecutionStatus;
  result: { summary?: string; text?: string; data?: Record<string, unknown>; changes?: unknown[]; undone?: boolean } | null;
  artifact_id: string | null;
  exit_code: number | null;
  error: string | null;
  duration_ms: number | null;
  created_at: number;
}
export interface Why {
  kind: string;
  complexity: string;
  why: string;
  score: number;
  parts: Record<"capability" | "quota" | "reliability" | "speed" | "context", number>;
  notes: { text: string; points: number }[];
  others: { name: string; provider: string; score: number }[];
  left_out: { name: string; provider: string; why: string | null; at: number | null }[];
  left_out_count: number;
}
export interface RunRequest {
  id: string;
  task_id: string | null;
  purpose: string;
  route_id: string;
  model: string;
  provider_id: string;
  status: string;
  input_tokens: number | null;
  output_tokens: number | null;
  latency_ms: number | null;
  error: string | null;
  why: Why | null;
  simulated: boolean;
  created_at: number;
}
export interface Artifact {
  id: string;
  project_id: string | null;
  run_id: string | null;
  task_id: string | null;
  name: string;
  mime: string;
  size: number;
  created_at: number;
}
export interface RunDetail {
  run: Run;
  tasks: Task[];
  tools: Execution[];
  requests: RunRequest[];
  artifacts: Artifact[];
  events: LiveEvent[];
  has_copy: boolean;
  at_work: boolean;
}

export type LiveEvent = { id?: number; seq: number; run_id: string; task_id?: string | null; at: number } & (
  | { type: "run_started"; mode: Mode; objective: string }
  | { type: "plan_ready"; tasks: number }
  | { type: "task_changed"; status: TaskStatus; title: string }
  | { type: "route_selected"; route_id: string; provider: string; model: string; why: string }
  | { type: "route_failed"; route_id: string; kind: string; message: string }
  | { type: "message_started"; message_id: string }
  | { type: "text_delta"; text: string }
  | { type: "thinking"; chars: number }
  | { type: "tool_call_started"; call_id: string; name: string }
  | { type: "tool_argument_delta"; call_id: string; delta: string }
  | { type: "tool_call_completed"; call_id: string; name: string; arguments: string }
  | { type: "tool_execution_started"; execution_id: string; call_id: string; name: string; summary: string }
  | { type: "tool_execution_completed"; execution_id: string; call_id: string; name: string; status: ExecutionStatus; summary: string; duration_ms: number }
  | { type: "approval_requested"; approval_id: string; execution_id: string | null; name: string; summary: string }
  | { type: "approval_resolved"; approval_id: string; state: string }
  | { type: "artifact_added"; artifact_id: string; name: string }
  | { type: "waiting"; reason: string; until: number | null }
  | { type: "usage_reported"; usage: Usage }
  | { type: "warning"; code: string; message: string }
  | { type: "error"; kind: string; message: string; advice: string }
  | { type: "message_completed"; message_id: string; finish: string }
  | { type: "run_completed"; status: RunStatus }
  | { type: "run_cancelled" }
  | { type: "run_changed"; status: RunStatus; note: string; until: number | null }
  | { type: "changed"; what: string }
);

export interface Approval {
  id: string;
  state: string;
  tool: string;
  title: string;
  summary: string;
  why: string;
  can_remember: boolean;
  subject: string | null;
  details: Record<string, unknown> | null;
  run_id: string | null;
  task_id: string | null;
  execution_id: string | null;
  conversation_id: string | null;
  project_id: string | null;
  created_at: number;
}

export type Window = string;
export interface Level {
  bucket_id: string;
  metric: string;
  label: string;
  window: Window;
  scope: string;
  limit: number | null;
  used: number;
  held: number;
  remaining: number | null;
  resets_at: number | null;
  source: "published_provider_default" | "account_api" | "response_header" | "user" | "assumed";
  from_provider: boolean;
  /** The model it belongs to. Null: it is for the whole account. */
  model?: string | null;
  /** Only in the list of providers: what is left of it, from 0 to 1. */
  left?: number | null;
}
export interface Capabilities {
  input: string[];
  output: string[];
  context_window: number | null;
  max_input: number | null;
  max_output: number | null;
  streaming: boolean | null;
  tools: boolean | null;
  parallel_tools: boolean | null;
  strict_schema: boolean | null;
  structured_output: boolean | null;
  json_mode: boolean | null;
  reasoning: boolean | null;
  reasoning_levels: string[];
  prompt_caching: boolean | null;
  embeddings: boolean | null;
  fim: boolean | null;
  parameters: string[];
}
export interface Privacy {
  trains_on_data: boolean | null;
  keeps_data: boolean | null;
  region: string | null;
  note: string | null;
  url: string | null;
}
export interface Sums {
  id: string;
  name: string;
  requests: number;
  succeeded: number;
  failed: number;
  input_tokens: number;
  output_tokens: number;
  reasoning_tokens: number;
  cached_tokens: number;
  unreported: number;
  request_units: number;
  cost_usd: number;
  cost_reported: number;
  first_token_ms: number | null;
  tokens_per_second: number | null;
}
export interface Mark {
  mark: number;
  /** In words: "your rating", "measured here", "measured at another provider" or "starting guess". */
  source: string;
  tests: number;
  /** How much of it was measured, from 0 to 1. */
  measured: number;
}
export interface Model {
  id: string;
  name: string;
  provider_id: string;
  provider: string;
  account_id: string;
  upstream_id: string;
  canonical_id: string;
  family: string;
  lineage: string;
  caps: Capabilities;
  free: boolean;
  costs: boolean;
  prices: Record<string, number>;
  price_checked_at: number | null;
  price_url: string | null;
  class: string;
  class_label: string;
  privacy: Privacy;
  promotion_ends_at: number | null;
  enabled: boolean;
  suspended: string | null;
  simulated: boolean;
  status: string;
  ready: boolean;
  reasons: string[];
  later: boolean;
  at: number | null;
  note: string | null;
  first_seen_at: number;
  last_seen_at: number | null;
  last_used_at: number | null;
  last_error: { kind?: string; message?: string; at?: number } | null;
  failures: number;
  levels: Level[];
  left: number | null;
  marks: Record<string, Mark> | null;
  scarce: boolean;
  record: Sums | null;
}
export interface Tier {
  id: string;
  label: string;
  funded: boolean | null;
  /** Whether it matters here if there is money on the account. */
  asks_money: boolean;
  unlock: string;
  class: string | null;
  limits: { label: string; metric: string; window: Window; limit: number | null; scope: string; source: string; note: string | null }[];
}
export interface Account {
  id: string;
  provider_id: string;
  label: string;
  has_key: boolean;
  facts: { funded: boolean | null; settings_off: string[]; tier: string; alarm?: string };
  status: "UNVERIFIED" | "WORKING" | "FAILED";
  note: string | null;
  verified_at: number | null;
  listed: number;
  free: number;
  ready: number;
  rests_until: number | null;
  blocked: { why: string; models: number } | null;
  levels: Level[];
  /** What the last full check found. */
  proof: Proof | null;
}
export interface Proof {
  at: number;
  version: string;
  /** `ok` is null when it could not be asked. */
  steps: { what: "answer" | "tools" | "format"; ok: boolean | null; model: string | null; note: string; ms: number | null }[];
}
export interface Provider {
  id: string;
  name: string;
  summary: string;
  website: string;
  key_url: string;
  docs: string[];
  class: string;
  class_label: string;
  needs_key: boolean;
  confidence: string;
  good_start: boolean;
  checked: string;
  price_url: string;
  overage: { kind: "stops" | "setting" | "charges" | "unknown"; setting?: string };
  overage_note: string;
  promotion_ends: string | null;
  privacy: Privacy;
  uses: string[];
  notes: string[];
  simulated: boolean;
  version: string;
  protocol: string;
  base_url: string;
  tiers: Tier[];
  enabled: boolean;
  /** Its description is a file in the app's folder and did not come with the app. */
  own: boolean;
  accounts: Account[];
}
export interface RefreshReport {
  models: number;
  free: number;
  new_free: string[];
  no_longer_free: string[];
  gone: string[];
}

export interface Project {
  id: string;
  name: string;
  root: string;
  /** False: only a backup from another computer names this folder. Nothing of it is opened until the user chooses it. */
  confirmed: boolean;
  description: string;
  instructions: string;
  permission_mode: "READ_ONLY" | "ASK_BEFORE_WRITE" | "WORKSPACE_WRITE" | "APPROVED_AUTOMATION";
  sensitivity: "normal" | "no_training" | "private";
  settings: {
    commands: Record<string, string[]>;
    off: string[];
    env: string[];
    prefer: string[];
    avoid: string[];
    run_requests: number;
    no_index: boolean;
  };
  archived: boolean;
  created_at: number;
  updated_at: number;
}
export interface Tool {
  name: string;
  title: string;
  description: string;
  category: string;
  access: string;
  side_effect: string;
  timeout_ms: number;
  idempotent: boolean;
  needs_project: boolean;
  returns: string;
  source: string;
  input: Record<string, unknown>;
  on: boolean;
  group: string | null;
  used: number;
  succeeded: number;
  missing: string | null;
}
export interface ToolServerConfig {
  command: string;
  args: string[];
  folder: string;
  env: Record<string, string>;
  pass_env: string[];
  secret_env: string[];
  url: string;
  headers: Record<string, string>;
  secret_headers: string[];
  about: string;
  always: boolean;
  free: boolean;
  trust: boolean;
  seconds: number;
  ask: Record<string, string>;
}
export interface ToolServer {
  id: string;
  project_id: string | null;
  name: string;
  config: ToolServerConfig;
  enabled: boolean;
  approved_at: number | null;
  found: {
    hello: { name: string; version: string; protocol: string; instructions: string };
    tools: { name: string; title: string; description: string; read_only: boolean; destructive: boolean | null; seen: boolean; offered_as: string }[];
    left_out: string[];
    at: number;
  };
  status: "off" | "ready" | "failed";
  note: string;
  /** What has to happen before it can be used. */
  needs: "approval" | "free" | null;
  /** Stands for exactly what the user looks at. */
  hash: string;
  program: string | null;
  problem: string | null;
  warnings: string[];
  running: boolean;
  busy: boolean;
}
export interface Weights {
  capability: number;
  quota: number;
  reliability: number;
  speed: number;
  context: number;
}
export interface Settings {
  cost: { strict_free: boolean; classes: string[]; use_case: "personal" | "commercial" | "research"; catalogue_max_hours: number; documentation_max_days: number };
  routing: {
    weights: Record<string, Weights>;
    reserve: number;
    guess_weight: number;
    max_attempts: number;
    max_wait_seconds: number;
    prefer: string[];
    avoid: string[];
    ratings: Record<string, Record<string, number>>;
    per_account: number;
  };
  network: { first_answer_seconds: number; silence_seconds: number; refresh_hours: number };
  agents: {
    workers: number; per_project: number; depth: number; children: number; model_calls: number; tool_calls: number;
    task_minutes: number; run_minutes: number; voices: number; repairs: number; approve_plan: boolean; copies: boolean;
    run_requests: number; run_tokens: number; go_on: boolean;
  };
  context: { fill: number; answer_tokens: number; summarize_above: number; retrieve: boolean; retrieve_tokens: number };
  tools: { command_seconds: number; output_kb: number; hosts: string[]; search_url: string; browser: string; off: string[] };
  bench: { requests_a_day: number; leave: number; wait_seconds: number; automatic: boolean };
  api: { on: boolean; port: number; network: boolean; requests_per_minute: number };
  look: {
    theme: "system" | "light" | "dark"; accent: string; text_size: number; density: "comfortable" | "compact";
    reduce_motion: boolean; send_with: "enter" | "ctrl_enter"; show_thinking: boolean; start_mode: Mode;
  };
  desktop: { stay: boolean; call: boolean; autostart: boolean; terminal: boolean };
  data: { practice: boolean; keep_chat_days: number; keep_run_days: number; keep_log_days: number; log_level: "error" | "warn" | "info" | "debug"; log_words: boolean; instructions: string; backup_every_days: number; keep_backups: number; backup_folder: string };
}
export interface Backup {
  path: string;
  name: string;
  size: number;
  made_at: number;
  why: "you" | "itself" | "before" | "update";
  version: string;
  conversations: number;
  /** Null: only the database, without the files beside it. */
  files: number | null;
  problem: string | null;
  /** The app made it on this computer. Any other brings chats along, but nothing that gives power. */
  ours: boolean;
}

export interface State {
  brand: { name: string; slug: string; tagline: string; about: string; identifier: string; website: string; source: string; licence: string };
  version: string;
  now: number;
  started_at: number;
  settings: Settings;
  defaults: Settings;
  ui: Record<string, unknown>;
  desktop: boolean;
  data: string;
  practice: boolean;
  accounts: number;
  ready: number;
  approvals: Approval[];
  at_work: number;
  problems: string[];
  /** This start brought a backup back. */
  brought_back: (Backup & { left_out: string[] }) | null;
  api: { address: string | null; problem: string | null };
}
