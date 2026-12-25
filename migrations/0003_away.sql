-- Bots of the user's own at Telegram and Discord. The tokens they are opened with are in the credential manager.
CREATE TABLE bots (
  service TEXT PRIMARY KEY CHECK (service IN ('telegram', 'discord')),
  bot_id TEXT NOT NULL,
  name TEXT NOT NULL,
  -- Its name in addresses.
  handle TEXT NOT NULL DEFAULT '',
  -- The last letters of the token, so that the user knows which one it is.
  hint TEXT NOT NULL DEFAULT '',
  -- The only account that is listened to, and the chat with it.
  owner_id TEXT,
  owner_name TEXT NOT NULL DEFAULT '',
  chat TEXT,
  -- Up to which message everything was taken, and when that was.
  last_letter INTEGER,
  last_at INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
) STRICT;

-- Which conversation goes on where. These stay when a bot is taken away, so that the same bot finds them again.
CREATE TABLE bot_chats (
  conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
  service TEXT NOT NULL,
  bot_id TEXT NOT NULL,
  place TEXT NOT NULL,
  -- What is written there from now on belongs to this one.
  current INTEGER NOT NULL DEFAULT 1,
  at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX bot_chats_current ON bot_chats(service, bot_id, place) WHERE current = 1;

-- Messages that came and were not worked off yet.
CREATE TABLE bot_letters (
  service TEXT NOT NULL REFERENCES bots(service) ON DELETE CASCADE,
  id INTEGER NOT NULL,
  place TEXT NOT NULL,
  what_json TEXT NOT NULL,
  sent_at INTEGER NOT NULL,
  came_at INTEGER NOT NULL,
  -- It waits for its turn in this conversation, whatever begins there in the meantime.
  conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
  -- It was being asked. If the app was closed then, nobody knows whether it still was.
  begun INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (service, id)
) STRICT;

-- Where the answer of a run goes, and how much of it was told there.
CREATE TABLE bot_answers (
  run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
  service TEXT NOT NULL REFERENCES bots(service) ON DELETE CASCADE,
  place TEXT NOT NULL,
  -- Something is still owed.
  open INTEGER NOT NULL DEFAULT 1,
  -- The message there that shows how far it is.
  note INTEGER,
  -- The last message of the conversation that was told, and when.
  upto INTEGER NOT NULL DEFAULT 0,
  told_at INTEGER NOT NULL DEFAULT 0,
  -- So many parts of what comes after that were sent.
  parts INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
) STRICT;

-- Other devices of the user that may open the app. Of their keys only hashes are kept.
CREATE TABLE devices (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  key_hash TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL,
  seen_at INTEGER
) STRICT;
