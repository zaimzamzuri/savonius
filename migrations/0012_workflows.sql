-- Workflows of the user's own ComfyUI that were taken over. In the app each of them is one more model that makes something.
CREATE TABLE workflows (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  -- picture, video, music or sound.
  makes TEXT NOT NULL,
  -- The nodes, where the words, the seed and the picture go, and the values that stand in the form.
  flow_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
