// What the engine sends. The names are the engine's own.

export type Mode = "instant" | "smart" | "coding" | "deep-work" | "consensus";
export type RunStatus =
  | "CREATED" | "PLANNING" | "RUNNING" | "PAUSED" | "WAITING_FOR_APPROVAL" | "WAITING_FOR_QUOTA" | "WAITING_FOR_ANSWER" | "INTERRUPTED"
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
  /** It has used private notes, so only models on the user's own computers read it. */
  at_home: boolean;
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
  /** Another program waits for it. Nobody is there to say yes, so whatever would have to be asked is refused. */
  alone?: boolean;
  requests?: number;
  resume_at?: number | null;
  /** The planned job that has started it. */
  planned?: PlannedBy;
  /** The program that has handed it in as a job, as it was called then. */
  program?: { key: string; name: string };
}
/** When a planned job starts. Times are those on the clock of the PC. */
export type When =
  | { kind: "once"; at: string }
  /** 1 is Monday. None: every day. */
  | { kind: "week"; days: number[]; times: string[] }
  | { kind: "month"; day: number; times: string[] }
  | { kind: "every"; minutes: number }
  /** `calm`: so many seconds nothing more must have changed. */
  | { kind: "files"; pattern: string; calm: number }
  /** Null: that of any service. */
  | { kind: "allowance"; account: string | null };
export interface PlannedBy {
  job: string;
  name: string;
  why: "time" | "missed" | "files" | "allowance" | "hand";
  look_only: boolean;
  again: boolean;
}
export interface PlannedJob {
  id: string;
  name: string;
  text: string;
  mode: Mode;
  project_id: string | null;
  route_id: string | null;
  when: When;
  look_only: boolean;
  /** What was missed is made up for, once. */
  make_up: boolean;
  same_chat: boolean;
  /** 0: as in the settings. */
  requests: number;
  is_on: boolean;
  /** Why it did not start the last time. */
  note: string | null;
  noted_at: number | null;
  conversation_id: string | null;
  created_at: number;
  updated_at: number;
  next: number[];
  last: Run | null;
}
export interface PlannedList {
  /** The time zone of the PC. */
  zone: string | null;
  jobs: PlannedJob[];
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
  /** What was there when it was taken back is kept, so it can come back. */
  redo: boolean;
  created_at: number;
}
export interface OpenConversation {
  conversation: Conversation;
  messages: Stored[];
  runs: Run[];
  steps: Step[];
  /** What tools brought back, by run. */
  pictures: Artifact[];
  /** What models have made here: pictures, sounds and the like, also what is still to be made. The oldest come first. */
  made: Piece[];
  /** What the app and its models have written down here. */
  learned: Note[];
  /** A text that waits to be taken to a website. */
  errand: Errand | null;
  /** The chats on websites that this conversation went on in, in the order in which they were begun. */
  web_chats: WebChat[];
  /** The video that is cut beside it. */
  film: string | null;
  more: boolean;
}

/** A question on its way to a chat website: the user takes the text there and brings the answer back. */
export interface Errand {
  id: string;
  run_id: string;
  conversation_id: string;
  website: string;
  /** Exactly what is to be pasted there. */
  text: string;
  tokens: number;
  about: {
    /** Why a new chat is begun there although there was one. */
    why: string;
    instructions: boolean;
    summary: boolean;
    turns: number;
    beginnings: number;
    left_out: number;
    notes: number;
    places: string[];
    /** Attached files whose text stands in the text. */
    files: string[];
    /** What has to be attached there by hand. */
    attach: { id: string; name: string; mime: string }[];
  };
  created_at: number;
  expires_at: number;
  /** The chat there that goes on. Null: the user begins a new one. */
  goes_on: WebChat | null;
  title: string;
  /** Null: the website is no longer on the list of the app. */
  site: Website | null;
}
export interface WebChat {
  id: string;
  website: string;
  number: number;
  /** As the user gave it, or empty. */
  address: string;
  tokens: number;
  first_message_id: string | null;
  why: string;
  closed: string | null;
  created_at: number;
  used_at: number;
}
export interface Website {
  id: string;
  name: string;
  maker: string;
  address: string;
  good_for: string;
  /** Both mean that the app never asks it by itself. */
  automatic: "blocked" | "unverified";
  why: string;
  terms: string;
  training: string;
  holds: number;
  holds_from: string;
}
export interface PastErrand {
  id: string;
  conversation_id: string;
  /** How the question began. */
  question: string;
  website: string;
  status: "ANSWERED" | "CANCELLED" | "EXPIRED";
  tokens: number;
  label: string | null;
  partial: boolean;
  created_at: number;
  ended_at: number | null;
}
export interface ByHand {
  /** The day on which the terms were read. */
  checked: string;
  websites: (Website & {
    route_id: string;
    off: boolean;
    usual_holds: number;
    /** Models of the same line that the app may ask by itself, and for nothing. */
    ways: { id: string; name: string; provider: string }[];
    chats: number;
    last: PastErrand | null;
  })[];
  errands: Errand[];
  past: PastErrand[];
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
  | { type: "loading"; reason: string }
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
  limits: { label: string; metric: string; window: Window; limit: number | null; scope: string; source: string; note: string | null; differs: boolean }[];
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
  /** The one to begin with. */
  first: boolean;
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
  /** The user added it by its address, so the form can change it. */
  from_form: boolean;
  accounts: Account[];
}
/** A service of the user's own, as the form knows it. */
export interface Service {
  name: string;
  address: string;
  format: "openai_chat" | "anthropic_messages" | "gemini" | null;
  money: "own_computer" | "free" | "unknown";
  context: number | null;
  tools: boolean | null;
  images: boolean;
  models: string[];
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
    /** Nothing is learned from its chats and jobs. */
    no_learning: boolean;
    /** Places in its files are also found by what they mean. */
    meaning: boolean;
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
    own_computers: "last" | "mixed" | "first" | "never";
  };
  network: { first_answer_seconds: number; silence_seconds: number; refresh_hours: number };
  agents: {
    workers: number; per_project: number; depth: number; children: number; model_calls: number; tool_calls: number;
    task_minutes: number; run_minutes: number; voices: number; repairs: number; approve_plan: boolean; copies: boolean;
    run_requests: number; run_tokens: number; go_on: boolean; keep_going: boolean;
  };
  context: {
    fill: number; answer_tokens: number; summarize_above: number; retrieve: boolean; retrieve_tokens: number; read_once: boolean;
  };
  brain: { learn: "all" | "jobs" | "off"; ask: "outside" | "all"; tokens: number; meaning: boolean };
  skills: { off: string[]; tokens: number };
  tools: { command_seconds: number; output_kb: number; hosts: string[]; search_url: string; search_first: "tavily" | "own"; browser: string; live_reload: boolean; watch_files: boolean; off: string[]; admin_ask: boolean; admin_minutes: number };
  local: { folder: string; build: string; idle_minutes: number; optimize_minutes: number };
  bench: { requests_a_day: number; leave: number; wait_seconds: number; automatic: boolean };
  voice: { listens: string; reads: string; language: string; speaker: string; speed: number; aloud: "speaking" | "always" | "never"; microphone: string };
  /** The builds of the two programs, "auto" for the right one, and the model that is taken for a kind of thing. */
  media: { pictures: string; sounds: string; films: string; models: Partial<Record<Makes, string>>; comfy: string };
  /** What the user took last in the video editor. */
  films: { folder: string; quality: FilmQuality; language: string };
  /** Chat websites that the user works with by hand. */
  by_hand: { off: string[]; holds: Record<string, number>; full: number; hours: number };
  api: { on: boolean; port: number; network: boolean; requests_per_minute: number };
  look: {
    theme: "system" | "light" | "dark"; accent: string; text_size: number; density: "comfortable" | "compact";
    reduce_motion: boolean; send_with: "enter" | "ctrl_enter"; show_thinking: boolean; start_mode: Mode;
  };
  desktop: { stay: boolean; call: boolean; autostart: boolean; terminal: boolean; look_for_updates: boolean; awake: boolean };
  away: { projects: string[]; mode: Mode | null; show_model: boolean; remote: boolean; port: number; awake: boolean };
  /** `work`: a kind of work, and the PC or the model on one that gets it. */
  pcs: { help: boolean; name: string; port: number; awake: boolean; work: Record<string, string> };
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

/** Instructions for one kind of work, in a folder of their own. */
export interface Skill {
  name: string;
  about: string;
  /** Only the user calls it. No model is told about it. */
  by_hand: boolean;
  license: string;
  needs: string;
  /** The tools it would like to use without a question. It never may. */
  tools: string;
  files: { path: string; size: number }[];
  size: number;
  on: boolean;
  /** Where it lies in a project. Null: it is one of the user's own. */
  place: string | null;
  /** It had the user's yes, and something in it is different since. */
  changed: boolean;
  problem: string | null;
  hash: string;
}
export interface WholeSkill extends Skill {
  text: string;
  warnings: string[];
}
/** One that could come in. */
export interface FoundSkill extends WholeSkill {
  replaces: boolean;
  /** Signs that nobody can see are in it. */
  hides: boolean;
  same: boolean;
}

/** A key for one of the user's other programs: for asking models, or for handing in jobs over MCP. */
export interface ApiKey {
  id: string;
  name: string;
  hint: string;
  scopes: {
    format: "openai" | "anthropic" | "mcp";
    /** Null: the program chooses. Otherwise a name from the list for programs. */
    model: string | null;
    project_id: string | null;
    /** Where jobs over MCP may work. */
    projects: string[];
    /** It may hand in questions that the user takes to a website. */
    by_hand: boolean;
  };
  created_at: number;
  last_used_at: number | null;
  /** The answers that the program can go on from. */
  kept: { answers: number; bytes: number };
}
export interface WebSearch {
  tavily: { plan: string; used: number; limit: number | null; left: number; charges: boolean; checked_at: number; hint: string; problem: string | null } | null;
  /** The address of a search server of the user's own. */
  own: string | null;
}

export interface VersionChange {
  version: string;
  date: string;
  text: string;
}
export interface UpdateView {
  version: string;
  /** This copy of the app knows where to look and whose signature counts. */
  possible: boolean;
  /** Why it cannot put a new version in its own place. */
  cannot: string | null;
  looked_at: number;
  /** Why the last look found nothing out. */
  in_vain: string | null;
  step: "none" | "looking" | "loading" | "waiting" | "installing";
  done: number;
  /** Why nothing of it comes at the moment. */
  waits: string | null;
  problem: string | null;
  waits_for: string[];
  news: { version: string; size: number | null; changes: VersionChange[]; hidden: boolean } | null;
  /** The version before this one, until the user has seen what changed. */
  updated: { from: string; changes: VersionChange[] } | null;
}

// Models on this computer ------------------------------------------------------------------------

export type Fit = "card" | "shared" | "slow" | "ram" | "too_large";
export type Goal = "balanced" | "fastest" | "longest";
export type Ahead = "repeats" | "own" | "helper";
/** How a model runs. Null: llama.cpp decides. */
export interface Tuning {
  context: number | null;
  card_layers: number | null;
  card_spare: number | null;
  experts: "auto" | "ram" | "layers";
  processor_share: number | null;
  threads: number | null;
  reading_threads: number | null;
  batch: number | null;
  micro_batch: number | null;
  ahead: Ahead[];
  ahead_most: number | null;
  /** A path. Null: the first one there is. Empty: none. */
  helper: string | null;
  eyes: string | null;
  eyes_in_ram: boolean;
  exact: "f16" | "q8" | "q4" | null;
  at_once: number | null;
  remember: number | null;
  load: "map" | "read" | "lock" | null;
  idle_minutes: number | null;
  extra: string;
  /** Another program that runs a file for llama.cpp. */
  engine?: Runs;
}
export interface Taken {
  card: number;
  ram: number;
  eyes: number;
  layers: [number, number] | null;
}
export interface Trial {
  tuning: Tuning;
  /** In tokens a second. */
  speed: { reading: number; writing: number; rewriting: number };
  /** Seconds for one step of an agent. */
  step: number;
  apart: number;
  taken: Taken;
}
export interface Tried {
  what: string;
  trial: Trial | null;
  kept: boolean;
  why: string;
}
export interface Outcome {
  goal: Goal;
  before: Trial;
  after: Trial;
  tried: Tried[];
  cut: boolean;
}
export interface Facts {
  name: string;
  architecture: string;
  licence: string;
  context: number;
  layers: number;
  weights: number;
  experts: number;
  tools: boolean;
  thinks: boolean;
  predicts: boolean;
  /** It looks at pictures without a file beside it. */
  sees?: boolean;
  part: "model" | "eyes" | "helper" | "embedding" | "listener" | "reader" | "other";
}
export interface Need {
  all: number;
  core: number;
  experts: boolean;
}
export interface Extra {
  label: string;
  path: string;
  size: number;
}
/** The program that runs a model. MLX is Apple's own and only exists on Macs, and OpenVINO is Intel's for its chips. Strata has
 *  models of its own, and Betelgeuse takes those of llama.cpp. */
export type Runs = "llama" | "mlx" | "openvino" | "strata" | "betelgeuse";
export interface LocalModel {
  id: string;
  /** Its id in the list of all models. */
  route_id: string;
  title: string;
  name: string;
  label: string;
  place: string;
  size: number;
  runs: Runs;
  /** The one that really runs it here: the user can choose Betelgeuse in the place of llama.cpp. */
  runner?: Runs;
  facts: Facts;
  eyes: Extra[];
  helpers: Extra[];
  state: "off" | "loading" | "ready" | "busy" | "leaving";
  /** Some of its files are still on their way. */
  coming: boolean;
  problem: string | null;
  need: Need;
  fit: Fit;
  tuning: Tuning;
  /** Tokens it remembers with these settings. */
  context: number;
  abilities: { context: number; tools: boolean; pictures: boolean; efforts: string[] } | null;
  /** The last start with these settings. */
  ran: { taken: Taken; loading: number; engine: string } | null;
  outcome: Outcome | null;
  tuned_at: number | null;
  used_at: number | null;
  /** False: the card, its driver or llama.cpp is another one since then. */
  tuned_here: boolean | null;
}
export interface Remote {
  path: string;
  size: number;
}
export interface LocalPick {
  id: string;
  name: string;
  about: string;
  repo: string;
  licence: string;
  files: Remote[];
  eyes: Remote | null;
  helper: Remote | null;
  facts: Facts;
  size: number;
  need: Need;
  fit: Fit;
  best: "overall" | "quick" | null;
  here: boolean;
  page: string;
}
export interface LocalDownload {
  id: string;
  repo: string;
  name: string;
  size: number;
  state: "waiting" | "loading" | "stopped" | "failed";
  problem: string | null;
  done?: number;
  speed?: number | null;
  /** Why nothing comes at the moment. It is tried again by itself. */
  waits?: string | null;
}
export interface LocalEngine {
  state: "missing" | "old" | "ready";
  there: { build: string; name: string; card: boolean; devices: string[] } | null;
  old: string | null;
  /** The build that fits this computer best. */
  first: string | null;
  /** Why it cannot come to this computer, if that can be changed. */
  lacks?: string | null;
  version: string;
  released: string;
  licence: string;
  page: string;
  choices: { id: string; name: string; size: number; card: boolean; fits: boolean }[];
  work: { name: string; size: number; done: number; waits: string | null } | null;
  problem: string | null;
}
export type OtherEngine = LocalEngine & { runs: Runs };
/** One of the list for Strata. */
export interface StrataModel {
  id: string;
  title: string;
  name: string;
  label: string;
  about: string;
  size: number;
  licence: string;
  page: string;
  place: string;
  here: boolean;
  need: Need;
  fit: Fit;
}
export interface Machine {
  processor: { name: string; cores: number; fast_cores: number; threads: number };
  memory: { total: number; free: number };
  /** `shared`: the graphics part of a Mac. It has no memory of its own, and `memory` is how much of the RAM it may use. */
  cards: { name: string; memory: number; free: number | null; shared: boolean; driver: string; busy: number | null }[];
  /** Graphics in a processor. They count as no card, because they take their memory from the RAM. */
  built_in?: { name: string; maker: string }[];
}
export interface Drive {
  /** What people call it. */
  name: string;
  path: string;
  total: number;
  free: number;
  kind: "ssd" | "disk" | "unknown";
}
export interface LocalView {
  folder: {
    path: string;
    /** It is the one in the app's own folder. */
    usual: boolean;
    room: number | null;
    /** A drive that would suit models better. */
    better: string | null;
  };
  engine: LocalEngine;
  /** MLX on a Mac, OpenVINO on a PC with a chip by Intel. Null: this computer can have neither. A PC with an earlier version
   *  of the app does not speak of it. */
  other?: OtherEngine | null;
  /** Strata and Betelgeuse, where the card suits them. */
  more?: OtherEngine[];
  models: LocalModel[];
  picks: LocalPick[];
  /** Models that only Strata runs. */
  strata?: StrataModel[];
  downloads: LocalDownload[];
  optimizing: { id: string; title: string; goal: Goal; what: string; tried: Tried[]; begun: number; until: number } | null;
  machine: Machine;
  drives: Drive[];
}
/** What one of the user's PCs tells about itself. */
export interface About {
  /** Of the app there. */
  version: string;
  name: string;
  /** `skip`: why it cannot answer. */
  models: { id: string; name: string | null; skip: string | null; caps: Capabilities }[];
  /** Those that are in memory. */
  awake: string[];
  /** The model that Optimize is trying out. */
  trying: string | null;
  machine: Machine;
}
/** Another PC of the user that runs models for this one. */
export interface Helper {
  id: string;
  name: string;
  address: string;
  created_at: number;
  seen_at: number | null;
  state: "looking" | "on" | "off";
  /** Why it cannot be asked. */
  why: string | null;
  about: About;
}
export interface PcsView {
  here: About;
  /** What the system calls this computer. */
  usual_name: string;
  helpers: Helper[];
  /** This PC as one that helps. */
  helping: {
    /** Null: it does not, or it cannot. */
    port: number | null;
    problem: string | null;
    code: Pick<Code, "text" | "until" | "lost"> | null;
    /** The PC that it helps. */
    main: { name: string; created_at: number; seen_at: number | null; there: boolean } | null;
    addresses: string[] | null;
  };
}
/** One that helps, found in the network. */
export interface FoundPc {
  name: string;
  address: string;
  /** It shows a code right now. */
  open: boolean;
  ours: boolean;
}

/** What writes down what somebody says, or reads answers aloud. */
export interface VoiceModel {
  id: string;
  does: "listen" | "read" | "find";
  name: string;
  about: string;
  licence: string;
  size: number;
  page: string;
  /** As short codes, like "ms" for Malay. */
  languages: string[];
  speakers: { id: string; name: string }[];
  /** It can read faster or slower. */
  speed: boolean;
  /** It works on the graphics card. */
  card: boolean;
  /** The PC that does this has what it needs. */
  fits: boolean;
  here: boolean;
  /** It is there, and so is llama.cpp. */
  ready: boolean;
  /** Its name in the list of models that are here. */
  file: string | null;
  coming: LocalDownload | null;
}
export interface VoiceView {
  models: VoiceModel[];
  /** The two that are used, or would be if they were here. */
  listens: string;
  reads: string;
  /** On this PC. */
  engine: { state: "ready" } | LocalEngine;
  /** The other PCs that do one of the two, because the user wants it so and they are there. */
  places: Partial<Record<VoiceModel["does"], { id: string; name: string; engine: { state: "ready" } | LocalEngine }>>;
}

/** What can be made on this computer, apart from answers. */
export type Makes = "picture" | "video" | "music" | "sound" | "speech";
/** A value of a model that the user can change. */
export interface Dial {
  id: string;
  name: string;
  note: string;
  kind: "whole" | "number" | "text" | "lines" | "choice";
  /** Null: the model decides. */
  usual: number | string | null;
  least: number | null;
  most: number | null;
  step: number | null;
  choices: string[];
  /** It stands in the form at once. */
  first: boolean;
  /** Where it goes: for a workflow the node and its input. */
  goes?: string;
}
export interface Maker {
  id: string;
  /** "words": it writes down what is said in a video. */
  makes: Makes | "words";
  name: string;
  about: string;
  licence: string;
  page: string;
  /** All of its files. */
  size: number;
  /** What of them is not here yet. */
  missing: number;
  here: boolean;
  coming: LocalDownload[];
  /** The graphics card has the memory that it wants. */
  suits: boolean;
  card: number;
  suggested: boolean;
  /** It can begin with a picture. */
  begins: boolean;
  shapes: [name: string, width: number, height: number][];
  dials: Dial[];
  /** That it understands. */
  languages: string[];
  used: boolean;
  /** It is a workflow of the user's own ComfyUI. */
  flow?: boolean;
}
/** The user's own ComfyUI. */
export interface ComfyView {
  address: string;
  here: boolean;
  version?: string;
  card?: string;
  problem?: string;
}
/** Something that it has made before. */
export interface ComfyRun {
  id: string;
  words: string;
  makes: Makes;
  at: number | null;
  nodes: number;
}
/** What can be set in a workflow. A place is "node/input", and stands before its name for the user. */
export interface FlowFound {
  graph: Record<string, unknown>;
  reading: { makes: Makes; ending: string; words: [string, string][]; seeds: string[]; firsts: [string, string][]; values: { dial: Dial; likely: boolean }[] };
  /** Kinds of nodes that are not installed there. */
  lacks: string[];
}
/** A workflow that was taken over. */
export interface Flow {
  id: string;
  name: string;
  makes: Makes;
  graph: Record<string, unknown>;
  words: string;
  seeds: string[];
  first: string | null;
  ending: string;
  dials: Dial[];
}
export type MediaSide = "pictures" | "sounds" | "films";
/** `lacks`: why it cannot come to this computer, and what helps. */
export type MediaEngine = LocalEngine & { title: string; lacks: string | null };
export interface MediaView {
  models: Maker[];
  engines: Record<MediaSide, MediaEngine>;
  /** `share`: 0 as long as the program does not say how far it is. `preview`: when it was painted. */
  now: { id: string; what: "waiting" | "loading" | "making" | "finishing"; share: number; preview: number | null } | null;
  /** What is being made, and what comes after it. */
  waiting: Piece[];
  ready: Record<Makes | "words", boolean>;
}
/** Something that was made, or that is still to be made. */
export interface Piece {
  id: string;
  makes: Makes;
  model: string;
  model_name: string;
  words: string;
  values: Record<string, number | string | null>;
  seed: number;
  first_id: string | null;
  status: "WAITING" | "WORKING" | "DONE" | "FAILED" | "STOPPED";
  problem: string | null;
  artifact_id: string | null;
  /** How long it plays. */
  seconds: number | null;
  conversation_id: string | null;
  run_id: string | null;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
  name: string | null;
  mime: string | null;
  size: number | null;
}

/** Something the app keeps for later chats. */
export interface Note {
  id: string;
  /** Null: it holds everywhere. */
  project_id: string | null;
  kind: string;
  text: string;
  source: "you" | "agent" | "learned" | (string & {});
  pinned: boolean;
  /** Only models on the user's own computers get it. */
  private: boolean;
  state: "on" | "waiting" | "off";
  /** Why it waits. */
  why: string | null;
  /** The older note whose place it takes after a yes. */
  instead_of: string | null;
  conversation_id: string | null;
  run_id: string | null;
  created_at: number;
  updated_at: number;
}
export interface NotesOf {
  project_id: string | null;
  notes: number;
  waiting: number;
  off: number;
  private: number;
  learned: number;
}
export interface BrainPage {
  /** `talk`: what the chat is called that it comes from. */
  notes: (Note & { talk: string | null })[];
  more: boolean;
  counts: NotesOf[];
}
/** The small model that finds by meaning. */
export interface Finder extends Pick<VoiceView, "models" | "engine" | "places"> {
  finds: string;
  works: boolean;
  notes: { all: number; ready: number };
}
interface Named {
  id: string;
  name: string;
}
export interface BrainFile {
  made_at: string;
  notes: number;
  private: number;
  waiting: number;
  projects: (Named & { notes: number; here: Named | null })[];
  sum: BroughtIn;
}
export interface BroughtIn {
  added: number;
  renewed: number;
  same: number;
  left_out: number;
}

/** What going back to the time before a message would do. */
export interface WayBack {
  messages: number;
  files: {
    path: string;
    kind: "new" | "changed" | "gone";
    /** Somebody else has changed it since. */
    others: boolean;
    /** Nobody has kept what was in it before. */
    lost: boolean;
  }[];
  stays: { what: string; unseen: boolean }[];
}

/** One line of a search on Hugging Face. */
export interface FoundRepo {
  repo: string;
  licence: string;
  gated: boolean;
  downloads: number;
  likes: number;
  updated: string;
  architecture: string;
  context: number;
  pictures: boolean;
  tools: boolean;
}
export interface RepoPage extends FoundRepo {
  page: string;
  /** Only with an earlier version of the app on another PC it is not said. */
  runs?: Runs;
  variants: { label: string; size: number; files: Remote[]; fit: Fit }[];
  eyes: { label: string; file: Remote }[];
  helpers: { label: string; file: Remote }[];
  /** The variant most people take. */
  usual: string | null;
}

/** A box of the page that waits for an answer. */
export interface PageAsks {
  kind: "alert" | "confirm" | "prompt";
  text: string;
  value: string;
}
/** The page beside the chat. */
export interface LiveState {
  id: string;
  /** "own", or the id of an agent's page. */
  page: string;
  /** Null: there is no page. */
  shown: {
    url: string;
    title: string;
    loading: boolean;
    size: { width: number; height: number };
    asks: PageAsks | null;
    /** Out on the internet, where a link of a page on this computer leads. */
    leads: string | null;
    /** Why the page is not there, and whether it may come by itself. */
    trouble: string | null;
    waits: boolean;
    note: string | null;
    /** It broke down. */
    lost: boolean;
    back: boolean;
    forward: boolean;
  } | null;
  /** The file of the project behind the page. */
  file: string | null;
  /** The page is on this computer. */
  local: boolean;
  agents: { id: string; url: string; title: string }[];
  /** What there is to see: programs that run, and pages in the folder, which have a file. */
  places: { url: string; title: string; file: string | null }[];
  starting: boolean;
  trouble: string | null;
}
/** A picture for a camera. */
export interface Dots {
  size: number;
  path: string;
}
/** A code that lets somebody in once. */
export interface Code {
  text: string;
  link: string | null;
  picture: Dots | null;
  until: number;
  /** It was tried too often. */
  lost: boolean;
}
export interface BotView {
  name: string;
  handle: string;
  /** The end of its token. */
  hint: string;
  owner: string | null;
  /** The bot can write to its owner. */
  reached: boolean;
  chats: number;
  link: string;
  open: boolean;
  topics: boolean;
  /** Others can add it to their servers. */
  public: boolean;
  trouble: string | null;
  code: Code | null;
}
export type Way =
  | { state: "off" | "missing" | "signed_out" | "stopped" | "no_names" | "starting" }
  | { state: "no_https"; link: string }
  | { state: "open"; address: string; problem: string | null }
  | { state: "trouble"; why: string };
export interface Device {
  id: string;
  name: string;
  created_at: number;
  seen_at: number | null;
  this: boolean;
}
export interface AwayView {
  bots: { telegram: BotView | null; discord: BotView | null };
  way: Way;
  devices: Device[];
  code: Code | null;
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
  /** Of the computer where the app runs: "windows", "macos" or "linux". */
  system: string;
  /** This window is on another device of the user. */
  far: boolean;
  /** Somebody may ask from elsewhere at any time, through a bot or from another device. */
  reached: boolean;
  data: string;
  practice: boolean;
  accounts: number;
  ready: number;
  approvals: Approval[];
  /** So many notes wait for a yes. */
  notes_waiting: number;
  /** So many texts wait to be taken to a website. */
  by_hand: number;
  /** Administrator rights. "always": the app itself was started with them. "none": not on this system. */
  admin: { here: "ask" | "always" | "none"; on: { conversation_id: string; since: number }[]; asks: string | null };
  at_work: number;
  /** What would stop if the app was closed now, and what waits to go on by itself. */
  unfinished: number;
  /** So many jobs start by themselves, as long as the app is there. */
  planned: number;
  /** The chats in which an agent has a page open. */
  live: string[];
  problems: string[];
  /** This start brought a backup back. */
  brought_back: (Backup & { left_out: string[] }) | null;
  api: { address: string | null; problem: string | null };
}

// Videos that are cut here. All times are milliseconds. ------------------------------------------

export interface Film {
  id: string;
  title: string;
  conversation_id: string | null;
  step: number;
  /** Where the finished video lies. */
  made: string | null;
  created_at: number;
  updated_at: number;
}
/** `play`: the part of the address under which its files are played. */
export interface FilmEntry {
  film: Film;
  long: number;
  width: number;
  height: number;
  files: number;
  cover: string | null;
  cover_kind: FilmFile["kind"] | null;
  play: string;
}
export interface FilmFile {
  letter: string;
  name: string;
  kind: "video" | "picture" | "sound";
  long: number;
  width: number;
  height: number;
  sound: boolean;
  scenes: { from: number; to: number; seen: string; focus: number | null }[];
  spoken: { language: string; lines: number } | null;
  path: string;
  /** So many small pictures stand beside each other in its strip. */
  stills: number;
  /** Its small copy is there, so it can be played. */
  ready: boolean;
  problem: string | null;
  missing: boolean;
}
export interface FilmClip {
  id: string;
  file: string;
  from: number;
  to: number;
  volume: number;
  /** What stays in view, in percent from the left. Null: what the scene says, or the middle. */
  focus: number | null;
  whole: boolean;
}
export interface FilmStyle {
  place: "top" | "middle" | "bottom";
  size: "small" | "normal" | "large";
  look: "plain" | "box";
  colour: string;
}
export type FilmTitle = FilmStyle & { id: string; text: string; from: number; to: number };
export interface FilmSound {
  id: string;
  file: string;
  at: number;
  from: number;
  to: number | null;
  volume: number;
  fade: number;
}
export interface FilmCut {
  width: number;
  height: number;
  fps: number;
  clips: FilmClip[];
  titles: FilmTitle[];
  sounds: FilmSound[];
  subtitles: FilmStyle & { show: string[] };
  /** How many lines there are in each language that nobody speaks in it. */
  says: Record<string, number>;
}
export interface FilmQuality {
  lines: number;
  crf: number;
  preset: string;
}
export type FilmTask =
  | { do: "prepare"; file: string }
  | { do: "words"; file: string; language: string }
  | { do: "look"; file: string }
  | { do: "translate"; language: string }
  | { do: "export"; folder: string; name: string; quality: FilmQuality };
export interface FilmLine {
  from: number;
  to: number;
  line: string;
  /** In the order of `languages`. */
  says: string[];
}
export interface FilmView {
  film: Film;
  cut: FilmCut;
  long: number;
  files: FilmFile[];
  languages: string[];
  lines: FilmLine[];
  steps: { n: number; who: string; what: string; at: number }[];
  work: (FilmTask & { id: number; share: number })[];
  problems: (FilmTask & { why: string })[];
  play: string;
  /** Sizes and borders of words, in shares of the film. */
  layout: { font: string; small: number; normal: number; large: number; second: number; side: number; edge: number; edge_of_tall: number };
  rates: number[];
  shapes: { name: string; width: number; height: number }[];
  /** One value of the wave stands for so long. */
  point: number;
  /** Where a finished video goes if nobody says otherwise. */
  folder: string;
}
