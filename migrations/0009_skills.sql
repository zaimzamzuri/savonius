-- Skills that lie in projects and have the user's yes. The skills themselves are files, there and in the app's own folder.
CREATE TABLE project_skills (
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  -- Stands for everything in it as the user has seen it. As soon as a letter is different the yes no longer counts.
  hash TEXT NOT NULL,
  allowed_at INTEGER NOT NULL,
  PRIMARY KEY (project_id, name)
) STRICT;
