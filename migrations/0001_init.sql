-- All times are UTC milliseconds. Money is US dollars. An unknown number is NULL, never 0.

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

-- Providers, accounts, models ------------------------------------------------------------------

CREATE TABLE providers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  protocol TEXT NOT NULL,
  base_url TEXT NOT NULL,
  cost_class TEXT NOT NULL DEFAULT 'UNKNOWN',
  enabled INTEGER NOT NULL DEFAULT 1,
  custom INTEGER NOT NULL DEFAULT 0,
  profile_version TEXT,
  profile_json TEXT NOT NULL,
  verified_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE provider_accounts (
  id TEXT PRIMARY KEY,
  provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
  label TEXT NOT NULL,
  -- The name of the entry in the system's credential manager. The key itself is never stored here.
  credential_ref TEXT,
  facts_json TEXT NOT NULL DEFAULT '{}',
  status TEXT NOT NULL DEFAULT 'UNVERIFIED',
  status_note TEXT,
  last_verified_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX provider_accounts_provider ON provider_accounts(provider_id);

CREATE TABLE models (
  id TEXT PRIMARY KEY,
  family TEXT NOT NULL,
  version TEXT,
  name TEXT NOT NULL,
  description TEXT,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE model_routes (
  id TEXT PRIMARY KEY,
  provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
  account_id TEXT NOT NULL REFERENCES provider_accounts(id) ON DELETE CASCADE,
  upstream_id TEXT NOT NULL,
  canonical_id TEXT NOT NULL REFERENCES models(id),
  name TEXT NOT NULL,
  cost_class TEXT NOT NULL,
  caps_json TEXT NOT NULL,
  price_json TEXT NOT NULL,
  overage_json TEXT NOT NULL,
  constraints_json TEXT NOT NULL,
  privacy_json TEXT NOT NULL,
  -- Extra request fields, refused fields and allowed uses, from the profile.
  more_json TEXT NOT NULL DEFAULT '{}',
  request_weight REAL NOT NULL DEFAULT 1,
  promotion_ends_at INTEGER,
  enabled INTEGER NOT NULL DEFAULT 1,
  status TEXT NOT NULL DEFAULT 'DISCOVERED',
  status_reasons_json TEXT NOT NULL DEFAULT '[]',
  -- Set when the provider charged for something that should have been free. Only the user can clear it.
  suspended TEXT,
  caps_verified_at INTEGER,
  first_seen_at INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  missing_since INTEGER,
  updated_at INTEGER NOT NULL,
  UNIQUE (account_id, upstream_id)
) STRICT;
CREATE INDEX model_routes_canonical ON model_routes(canonical_id);

-- What changes from request to request, kept apart from what the provider publishes.
CREATE TABLE route_state (
  route_id TEXT PRIMARY KEY REFERENCES model_routes(id) ON DELETE CASCADE,
  cooldown_until INTEGER,
  cooldown_reason TEXT,
  failures INTEGER NOT NULL DEFAULT 0,
  last_error_json TEXT,
  last_used_at INTEGER,
  calibration_json TEXT NOT NULL DEFAULT '{"factor":1.0,"samples":0}'
) STRICT;

-- Allowances -----------------------------------------------------------------------------------

CREATE TABLE quota_buckets (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES provider_accounts(id) ON DELETE CASCADE,
  scope TEXT NOT NULL,
  metric TEXT NOT NULL,
  window TEXT NOT NULL,
  limit_value REAL,
  constraint_json TEXT NOT NULL,
  source TEXT NOT NULL,
  -- What the provider itself said last. It also counts what other programs used on the same account.
  reported_remaining REAL,
  reported_at INTEGER,
  reported_reset_at INTEGER,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX quota_buckets_account ON quota_buckets(account_id);

-- The ledger. What is left in an allowance is always worked out from these rows, so it cannot drift.
CREATE TABLE quota_reservations (
  n INTEGER PRIMARY KEY,
  reservation_id TEXT NOT NULL,
  bucket_id TEXT NOT NULL REFERENCES quota_buckets(id) ON DELETE CASCADE,
  request_id TEXT NOT NULL,
  reserved REAL NOT NULL,
  settled REAL,
  state TEXT NOT NULL CHECK (state IN ('held', 'settled', 'released', 'expired')),
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  settled_at INTEGER,
  UNIQUE (reservation_id, bucket_id)
) STRICT;
CREATE INDEX quota_reservations_bucket ON quota_reservations(bucket_id, created_at);
CREATE INDEX quota_reservations_held ON quota_reservations(expires_at) WHERE state = 'held';

-- Projects and conversations -------------------------------------------------------------------

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  root TEXT NOT NULL,
  -- 0: a backup from another computer named this folder, and nobody has chosen it here yet.
  confirmed INTEGER NOT NULL DEFAULT 1,
  description TEXT NOT NULL DEFAULT '',
  instructions TEXT NOT NULL DEFAULT '',
  permission_mode TEXT NOT NULL DEFAULT 'ASK_BEFORE_WRITE',
  sensitivity TEXT NOT NULL DEFAULT 'normal',
  settings_json TEXT NOT NULL DEFAULT '{}',
  archived INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE conversations (
  id TEXT PRIMARY KEY,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  mode TEXT NOT NULL DEFAULT 'smart',
  -- NULL: the router chooses.
  route_id TEXT,
  -- The older part of a long conversation in a few words, up to this message.
  summary TEXT NOT NULL DEFAULT '',
  summary_upto INTEGER NOT NULL DEFAULT 0,
  pinned INTEGER NOT NULL DEFAULT 0,
  archived INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX conversations_recent ON conversations(archived, updated_at DESC);
CREATE INDEX conversations_project ON conversations(project_id);

CREATE TABLE messages (
  n INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  run_id TEXT,
  role TEXT NOT NULL,
  -- The words alone, for search. content_json is the whole message.
  text TEXT NOT NULL DEFAULT '',
  content_json TEXT NOT NULL,
  route_id TEXT,
  route_label TEXT,
  usage_json TEXT,
  status TEXT NOT NULL DEFAULT 'complete' CHECK (status IN ('complete', 'partial', 'failed')),
  simulated INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX messages_conversation ON messages(conversation_id, n);

CREATE VIRTUAL TABLE messages_fts USING fts5(text, content='messages', content_rowid='n', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER messages_added AFTER INSERT ON messages BEGIN
  INSERT INTO messages_fts(rowid, text) VALUES (new.n, new.text);
END;
CREATE TRIGGER messages_removed AFTER DELETE ON messages BEGIN
  INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.n, old.text);
END;
CREATE TRIGGER messages_changed AFTER UPDATE OF text ON messages BEGIN
  INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.n, old.text);
  INSERT INTO messages_fts(rowid, text) VALUES (new.n, new.text);
END;

-- Runs, tasks and what they did ----------------------------------------------------------------

CREATE TABLE runs (
  id TEXT PRIMARY KEY,
  conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  mode TEXT NOT NULL,
  status TEXT NOT NULL,
  objective TEXT NOT NULL,
  budget_json TEXT NOT NULL DEFAULT '{}',
  result_json TEXT,
  error TEXT,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  completed_at INTEGER,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX runs_recent ON runs(created_at DESC);
CREATE INDEX runs_status ON runs(status);
CREATE INDEX runs_conversation ON runs(conversation_id);
CREATE INDEX runs_project ON runs(project_id);

CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  parent_task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
  -- The short name the plan uses for it.
  key TEXT NOT NULL,
  role TEXT NOT NULL,
  title TEXT NOT NULL,
  objective TEXT NOT NULL,
  priority INTEGER NOT NULL DEFAULT 0,
  depth INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL,
  spec_json TEXT NOT NULL DEFAULT '{}',
  output_json TEXT,
  error TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  completed_at INTEGER,
  updated_at INTEGER NOT NULL,
  UNIQUE (run_id, key)
) STRICT;
CREATE INDEX tasks_parent ON tasks(parent_task_id);

CREATE TABLE task_dependencies (
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  depends_on_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  -- 1: the task may start even if the other one failed.
  even_if_failed INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (task_id, depends_on_task_id),
  CHECK (task_id <> depends_on_task_id)
) STRICT;
CREATE INDEX task_dependencies_on ON task_dependencies(depends_on_task_id);

CREATE TABLE run_events (
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  task_id TEXT,
  at INTEGER NOT NULL,
  event_json TEXT NOT NULL,
  PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE model_requests (
  id TEXT PRIMARY KEY,
  run_id TEXT,
  task_id TEXT,
  conversation_id TEXT,
  route_id TEXT NOT NULL,
  provider_id TEXT NOT NULL,
  account_id TEXT NOT NULL,
  upstream_id TEXT NOT NULL,
  canonical_id TEXT NOT NULL,
  purpose TEXT NOT NULL,
  kind TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'partial', 'failed', 'cancelled')),
  simulated INTEGER NOT NULL DEFAULT 0,
  estimated_input INTEGER,
  max_output INTEGER,
  input_tokens INTEGER,
  output_tokens INTEGER,
  reasoning_tokens INTEGER,
  cached_tokens INTEGER,
  request_units REAL,
  cost_usd REAL,
  usage_status TEXT NOT NULL DEFAULT 'unknown' CHECK (usage_status IN ('reported', 'partial', 'unknown')),
  first_token_ms INTEGER,
  latency_ms INTEGER,
  error_kind TEXT,
  error_message TEXT,
  why_json TEXT,
  created_at INTEGER NOT NULL,
  completed_at INTEGER
) STRICT;
CREATE INDEX model_requests_recent ON model_requests(created_at DESC);
CREATE INDEX model_requests_route ON model_requests(route_id, created_at DESC);
CREATE INDEX model_requests_run ON model_requests(run_id);

CREATE TABLE tool_executions (
  id TEXT PRIMARY KEY,
  run_id TEXT,
  task_id TEXT,
  conversation_id TEXT,
  project_id TEXT,
  call_id TEXT NOT NULL,
  tool TEXT NOT NULL,
  side_effect TEXT NOT NULL,
  arguments_json TEXT NOT NULL,
  arguments_hash TEXT NOT NULL,
  status TEXT NOT NULL,
  result_json TEXT,
  artifact_id TEXT,
  approval_id TEXT,
  exit_code INTEGER,
  error TEXT,
  duration_ms INTEGER,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  completed_at INTEGER
) STRICT;
CREATE INDEX tool_executions_run ON tool_executions(run_id, created_at);
CREATE INDEX tool_executions_status ON tool_executions(status);
CREATE INDEX tool_executions_conversation ON tool_executions(conversation_id);

CREATE TABLE permissions (
  id TEXT PRIMARY KEY,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  tool TEXT NOT NULL,
  decision TEXT NOT NULL CHECK (decision IN ('allow', 'ask', 'deny')),
  -- What exactly it covers, for example one program name. NULL covers the whole tool.
  subject TEXT,
  session_id TEXT,
  expires_at INTEGER,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE approvals (
  id TEXT PRIMARY KEY,
  run_id TEXT,
  task_id TEXT,
  execution_id TEXT,
  tool TEXT NOT NULL,
  summary TEXT NOT NULL,
  details_json TEXT NOT NULL DEFAULT '{}',
  state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'denied', 'withdrawn')),
  created_at INTEGER NOT NULL,
  resolved_at INTEGER
) STRICT;
CREATE INDEX approvals_pending ON approvals(created_at) WHERE state = 'pending';
CREATE INDEX approvals_run ON approvals(run_id);

CREATE TABLE artifacts (
  id TEXT PRIMARY KEY,
  project_id TEXT,
  run_id TEXT,
  task_id TEXT,
  name TEXT NOT NULL,
  file_path TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  mime_type TEXT NOT NULL,
  file_size INTEGER NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX artifacts_run ON artifacts(run_id);

CREATE TABLE checkpoints (
  n INTEGER PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  task_id TEXT,
  state_json TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX checkpoints_run ON checkpoints(run_id, task_id, n DESC);

-- Knowledge ------------------------------------------------------------------------------------

CREATE TABLE memories (
  n INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  source TEXT,
  pinned INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE VIRTUAL TABLE memories_fts USING fts5(text, content='memories', content_rowid='n', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER memories_added AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, text) VALUES (new.n, new.text);
END;
CREATE TRIGGER memories_removed AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, text) VALUES ('delete', old.n, old.text);
END;
CREATE TRIGGER memories_changed AFTER UPDATE OF text ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, text) VALUES ('delete', old.n, old.text);
  INSERT INTO memories_fts(rowid, text) VALUES (new.n, new.text);
END;

CREATE TABLE documents (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  path TEXT NOT NULL,
  mime TEXT NOT NULL,
  size INTEGER NOT NULL,
  modified_at INTEGER NOT NULL,
  content_hash TEXT NOT NULL,
  indexed_at INTEGER NOT NULL,
  UNIQUE (project_id, path)
) STRICT;
CREATE TABLE document_chunks (
  n INTEGER PRIMARY KEY,
  document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
  project_id TEXT NOT NULL,
  first_line INTEGER NOT NULL,
  last_line INTEGER NOT NULL,
  -- The path and names count in a search as well as the text.
  title TEXT NOT NULL,
  text TEXT NOT NULL
) STRICT;
CREATE INDEX document_chunks_document ON document_chunks(document_id);
CREATE VIRTUAL TABLE document_chunks_fts USING fts5(title, text, content='document_chunks', content_rowid='n', tokenize="unicode61 remove_diacritics 2 tokenchars '_'");
CREATE TRIGGER document_chunks_added AFTER INSERT ON document_chunks BEGIN
  INSERT INTO document_chunks_fts(rowid, title, text) VALUES (new.n, new.title, new.text);
END;
CREATE TRIGGER document_chunks_removed AFTER DELETE ON document_chunks BEGIN
  INSERT INTO document_chunks_fts(document_chunks_fts, rowid, title, text) VALUES ('delete', old.n, old.title, old.text);
END;

-- Benchmarks, MCP, local API -------------------------------------------------------------------

CREATE TABLE benchmark_runs (
  id TEXT PRIMARY KEY,
  profile TEXT NOT NULL,
  status TEXT NOT NULL,
  -- What was asked for, and the limits that held at that time.
  budget_json TEXT NOT NULL DEFAULT '{}',
  -- How far it came, and what was left out and why.
  report_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  completed_at INTEGER
) STRICT;
CREATE TABLE benchmark_results (
  id TEXT PRIMARY KEY,
  benchmark_run_id TEXT NOT NULL REFERENCES benchmark_runs(id) ON DELETE CASCADE,
  route_id TEXT NOT NULL,
  canonical_id TEXT NOT NULL,
  benchmark_id TEXT NOT NULL,
  benchmark_version INTEGER NOT NULL,
  category TEXT NOT NULL,
  -- What the router compares models by.
  kind TEXT NOT NULL,
  score REAL NOT NULL CHECK (score BETWEEN 0 AND 1),
  success INTEGER NOT NULL,
  simulated INTEGER NOT NULL DEFAULT 0,
  metrics_json TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX benchmark_results_route ON benchmark_results(route_id, benchmark_id, created_at DESC);
CREATE INDEX benchmark_results_recent ON benchmark_results(created_at);

CREATE TABLE mcp_servers (
  id TEXT PRIMARY KEY,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  config_json TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0,
  approved_at INTEGER,
  -- The user approved exactly this configuration. Any change needs a new approval.
  approved_hash TEXT,
  -- What it said about itself and its tools, and which of the tools the user has seen.
  found_json TEXT NOT NULL DEFAULT '{}',
  status TEXT NOT NULL DEFAULT 'OFF',
  status_note TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE api_keys (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  -- Only a hash: the key is shown once, when it is made.
  key_hash TEXT NOT NULL UNIQUE,
  hint TEXT NOT NULL,
  scopes_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  last_used_at INTEGER,
  revoked_at INTEGER
) STRICT;

CREATE TABLE audit (
  n INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  kind TEXT NOT NULL,
  detail_json TEXT NOT NULL
) STRICT;
CREATE INDEX audit_kind ON audit(kind, at DESC);
