-- What other programs can go on from. All of it belongs to one key.

-- An answer that a program asked for. It never changes. The next one names it, and when two name the same one, the
-- conversation goes on in two ways.
CREATE TABLE answers (
  id TEXT PRIMARY KEY,
  key_id TEXT NOT NULL REFERENCES api_keys(id) ON DELETE CASCADE,
  -- A key can be given another project. What was said in the old one stays there.
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  previous_id TEXT,
  status TEXT NOT NULL,
  -- What was new in the request, and what the format of the program repeats of it.
  asked_json TEXT NOT NULL,
  about_json TEXT NOT NULL,
  answer_json TEXT,
  -- How it ended: why the model stopped, what was used, where it came from, or what went wrong.
  end_json TEXT NOT NULL DEFAULT '{}',
  -- 1: nobody waits for it. The app works on it, or the user takes it to a website, and the program looks again later.
  background INTEGER NOT NULL DEFAULT 0,
  -- Work of the app itself. The conversation goes on there as long as this answer is the last word in it.
  run_id TEXT REFERENCES runs(id) ON DELETE SET NULL,
  conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE,
  message_id TEXT,
  -- Bytes, so that nobody has to read all of them to know how much is kept.
  size INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  ended_at INTEGER,
  -- When somebody last went on from it, or from one that builds on it. So it is never older than theirs.
  used_at INTEGER NOT NULL
) STRICT;
CREATE INDEX answers_key ON answers(key_id, used_at, size);
CREATE INDEX answers_open ON answers(created_at) WHERE status = 'IN_PROGRESS';
CREATE INDEX answers_run ON answers(run_id);
CREATE INDEX answers_conversation ON answers(conversation_id);
CREATE INDEX answers_project ON answers(project_id);

-- A conversation under a name that the program gave it.
CREATE TABLE threads (
  key_id TEXT NOT NULL REFERENCES api_keys(id) ON DELETE CASCADE,
  -- '': none. The project itself is held by the answer.
  project TEXT NOT NULL,
  name TEXT NOT NULL,
  -- Its last answer, and how many there were.
  head TEXT NOT NULL REFERENCES answers(id) ON DELETE CASCADE,
  revision INTEGER NOT NULL,
  PRIMARY KEY (key_id, project, name)
) STRICT;
CREATE INDEX threads_head ON threads(head);

-- What a request with an "Idempotency-Key" has led to. When it comes again, nothing is done twice.
CREATE TABLE repeats (
  key_id TEXT NOT NULL REFERENCES api_keys(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  -- A hash of the request, because the same name must not be used for another one.
  asked TEXT NOT NULL,
  -- The work of the app that was begun for it. When the user has deleted that, it was still begun, so its id stays.
  run_id TEXT,
  -- Its answer, if that is kept.
  answer_id TEXT REFERENCES answers(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (key_id, name)
) STRICT;
CREATE INDEX repeats_answer ON repeats(answer_id);
