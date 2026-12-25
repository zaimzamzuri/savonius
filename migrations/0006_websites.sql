-- Websites that the user works with by hand. The app itself never opens, asks or reads them.

-- A question on its way: the text the user takes to a website, and the answer they bring back.
CREATE TABLE errands (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  website TEXT NOT NULL,
  -- The chat there that goes on. NULL: the user begins a new one.
  web_chat_id TEXT REFERENCES web_chats(id) ON DELETE SET NULL,
  -- Exactly what is to be pasted there. It never changes.
  text TEXT NOT NULL,
  tokens INTEGER NOT NULL,
  -- What goes along, what the user attaches there by hand, and why a new chat begins.
  about_json TEXT NOT NULL,
  -- The last message of the conversation when it was written. An answer belongs behind this one and nowhere else.
  head INTEGER NOT NULL,
  -- What the instructions were then.
  told TEXT NOT NULL,
  status TEXT NOT NULL,
  answer_hash TEXT,
  message_id TEXT,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  ended_at INTEGER
) STRICT;
CREATE UNIQUE INDEX errands_open ON errands(run_id) WHERE status = 'OPEN';
CREATE INDEX errands_run ON errands(run_id);
CREATE INDEX errands_conversation ON errands(conversation_id);

-- A chat on such a website that belongs to a conversation here. One conversation can have many of them, one after the other.
CREATE TABLE web_chats (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  website TEXT NOT NULL,
  number INTEGER NOT NULL,
  -- As the user wrote it down. It is shown to them, and never opened by the app.
  address TEXT NOT NULL DEFAULT '',
  -- Up to which message it knows the conversation, and what that beginning looked like.
  seen INTEGER NOT NULL,
  knows TEXT NOT NULL,
  told TEXT NOT NULL,
  -- Notes and parts of files that it got.
  things_json TEXT NOT NULL DEFAULT '[]',
  tokens INTEGER NOT NULL,
  -- The first answer that came from it. The window shows there that a new chat was begun.
  first_message_id TEXT,
  -- Why it was begun, and why it is not used any more.
  why TEXT NOT NULL DEFAULT '',
  closed TEXT,
  created_at INTEGER NOT NULL,
  used_at INTEGER NOT NULL
) STRICT;
CREATE INDEX web_chats_conversation ON web_chats(conversation_id, website);
