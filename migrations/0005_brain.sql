-- The Brain: notes that the app writes itself, where they come from, and what they mean as numbers.

-- 'on': models get it. 'waiting': the user has not said yes to it. 'off': it is kept, and no model gets it.
ALTER TABLE memories ADD COLUMN state TEXT NOT NULL DEFAULT 'on' CHECK (state IN ('on', 'waiting', 'off'));
-- Only models on the user's own computers get it.
ALTER TABLE memories ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
-- Where it was learned. Both may be gone by now.
ALTER TABLE memories ADD COLUMN conversation_id TEXT;
ALTER TABLE memories ADD COLUMN run_id TEXT;
-- Why it waits, in words for the user.
ALTER TABLE memories ADD COLUMN why TEXT;
-- The older note whose place it takes as soon as the user has said yes.
ALTER TABLE memories ADD COLUMN instead_of TEXT;
CREATE INDEX memories_talk ON memories(conversation_id);

-- What a note means, as numbers from the model named here. Notes with similar numbers say similar things.
CREATE TABLE meanings (
  memory_id TEXT PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
  model TEXT NOT NULL,
  numbers BLOB NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TRIGGER memories_reworded AFTER UPDATE OF text ON memories BEGIN
  DELETE FROM meanings WHERE memory_id = new.id;
END;

-- The same for the pieces of files, in projects where the user wants that.
CREATE TABLE chunk_meanings (
  chunk INTEGER PRIMARY KEY REFERENCES document_chunks(n) ON DELETE CASCADE,
  project_id TEXT NOT NULL,
  model TEXT NOT NULL,
  numbers BLOB NOT NULL
) STRICT;
CREATE INDEX chunk_meanings_project ON chunk_meanings(project_id);
CREATE INDEX document_chunks_project ON document_chunks(project_id);

-- Up to which message the app has learned from it. What was said before this version is left alone.
ALTER TABLE conversations ADD COLUMN learned_upto INTEGER NOT NULL DEFAULT 0;
-- Something that others wrote was read here, in words for the user. What comes out of it needs a yes, because it can hide
-- instructions. Nobody wrote that down before this version.
ALTER TABLE conversations ADD COLUMN outside TEXT;
UPDATE conversations SET learned_upto = coalesce((SELECT max(n) FROM messages WHERE conversation_id = conversations.id), 0),
  outside = 'It comes from a chat that is older than this version of the app.';
-- It has used private notes, so only models on the user's own computers may read it.
ALTER TABLE conversations ADD COLUMN at_home INTEGER NOT NULL DEFAULT 0;
