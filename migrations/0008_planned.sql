-- Jobs that start by themselves. What they start are ordinary runs, which know the job they belong to (options.planned).
CREATE TABLE planned_jobs (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  text TEXT NOT NULL,
  mode TEXT NOT NULL,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  -- NULL: the router chooses.
  route_id TEXT,
  -- When it starts, as the user has said it. The moment itself is worked out from that each time.
  when_json TEXT NOT NULL,
  ways_json TEXT NOT NULL DEFAULT '{}',
  is_on INTEGER NOT NULL DEFAULT 1,
  -- Why it did not start the last time, and when that was.
  note TEXT,
  noted_at INTEGER,
  -- The chat of its last run.
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  -- Up to this moment the plan is carried out.
  since INTEGER NOT NULL,
  -- What it compares with: the files as they were, or the accounts that have nothing left.
  seen_json TEXT NOT NULL DEFAULT 'null'
) STRICT;
CREATE INDEX planned_jobs_project ON planned_jobs(project_id);
CREATE INDEX planned_jobs_conversation ON planned_jobs(conversation_id);
CREATE INDEX runs_planned ON runs(json_extract(budget_json, '$.planned.job'));

-- Whether a call may have changed files of the project itself without saying which, as programs do.
ALTER TABLE tool_executions ADD COLUMN silent INTEGER NOT NULL DEFAULT 0 CHECK (silent IN (0, 1));
CREATE INDEX tool_executions_project ON tool_executions(project_id, created_at);
