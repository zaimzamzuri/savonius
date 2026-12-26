-- Pictures, videos, music, sounds and spoken texts that were made on this computer. The file is an artifact that belongs to
-- no run and no project, so it stays when the chat goes in which somebody asked for it.
CREATE TABLE media (
  id TEXT PRIMARY KEY,
  -- picture, video, music, sound or speech.
  makes TEXT NOT NULL,
  model TEXT NOT NULL,
  model_name TEXT NOT NULL,
  words TEXT NOT NULL,
  -- With these and the seed the same comes out again.
  values_json TEXT NOT NULL,
  seed INTEGER NOT NULL,
  -- The picture that a video begins with.
  first_id TEXT,
  status TEXT NOT NULL,
  problem TEXT,
  artifact_id TEXT,
  seconds REAL,
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  run_id TEXT REFERENCES runs(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  finished_at INTEGER
) STRICT;
CREATE INDEX media_created ON media(created_at);
CREATE INDEX media_conversation ON media(conversation_id);
CREATE INDEX media_run ON media(run_id);
