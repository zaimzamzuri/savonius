-- The user's other computers. This one's own key is in the credential manager.
CREATE TABLE pcs (
  id TEXT PRIMARY KEY,
  -- 'helper': it runs models for this computer. 'main': this computer runs models for it.
  role TEXT NOT NULL CHECK (role IN ('helper', 'main')),
  name TEXT NOT NULL,
  -- The public half of its key. By that it is known.
  key TEXT NOT NULL,
  -- Where it was found the last time.
  address TEXT NOT NULL DEFAULT '',
  -- What it said about itself the last time: its hardware and its models.
  about_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  seen_at INTEGER,
  UNIQUE (role, key)
) STRICT;
