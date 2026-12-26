-- Videos that are cut here. The files they are made of stay where they are and are only read.
CREATE TABLE films (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  -- The chat beside it. When that is deleted, the film stays and gets a new one.
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  -- The state that is shown. Later ones are there until something new is changed.
  step INTEGER NOT NULL,
  -- Where the last finished video was saved.
  made TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX films_conversation ON films(conversation_id);

CREATE TABLE film_files (
  film_id TEXT NOT NULL REFERENCES films(id) ON DELETE CASCADE,
  -- How the film names it: a, b, d …
  letter TEXT NOT NULL,
  path TEXT NOT NULL,
  -- Set for something out of the gallery. Then this counts and not the path.
  artifact_id TEXT,
  -- Its size and when it was changed last. Anything else is another file under the same name.
  stamp TEXT NOT NULL,
  -- 1: its pauses and scenes are known.
  ready INTEGER NOT NULL,
  problem TEXT,
  -- What was found out about it, and what is said in it.
  facts_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (film_id, letter)
) STRICT;

-- Every state of a film as a whole. So going back is only a matter of the number.
CREATE TABLE film_steps (
  film_id TEXT NOT NULL REFERENCES films(id) ON DELETE CASCADE,
  n INTEGER NOT NULL,
  -- "you" or "ai".
  who TEXT NOT NULL,
  what TEXT NOT NULL,
  cut_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (film_id, n)
) STRICT;
