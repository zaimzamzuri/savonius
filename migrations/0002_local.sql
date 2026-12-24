-- What searches took from the free credits of a search service. What is left is worked out from these rows and from what
-- the service said last.
CREATE TABLE search_credits (
  id TEXT PRIMARY KEY,
  service TEXT NOT NULL,
  reserved REAL NOT NULL,
  settled REAL,
  state TEXT NOT NULL CHECK (state IN ('held', 'settled', 'released')),
  created_at INTEGER NOT NULL,
  settled_at INTEGER
) STRICT;
CREATE INDEX search_credits_time ON search_credits(created_at);

-- What is remembered about the models on this computer, by the place of their first file in the folder for models. Which
-- models there are is not written here: the folder itself says so.
CREATE TABLE local_models (
  path TEXT PRIMARY KEY,
  tuning_json TEXT NOT NULL DEFAULT '{}',
  -- What it can do, as it said itself when it ran.
  abilities_json TEXT,
  -- The last start: with which settings, and how much memory it took.
  ran_json TEXT,
  -- What Optimize found, and for which computer and which llama.cpp that holds.
  outcome_json TEXT,
  tuned_for TEXT,
  tuned_at INTEGER,
  used_at INTEGER,
  updated_at INTEGER NOT NULL
) STRICT;

-- Models that are still to come. A row is gone when all of its files are there.
CREATE TABLE local_downloads (
  id TEXT PRIMARY KEY,
  repo TEXT NOT NULL,
  revision TEXT NOT NULL,
  name TEXT NOT NULL,
  files_json TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('waiting', 'stopped', 'failed')),
  problem TEXT,
  created_at INTEGER NOT NULL
) STRICT;
