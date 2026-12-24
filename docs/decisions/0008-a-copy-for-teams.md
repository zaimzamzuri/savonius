# 8. Teams work in a copy of the project

2026-12-23

**Context.** Several agents write at the same time. The user wants to see one result, not forty questions.

**Decision.** Deep Work makes a plain copy of the project in the app's own folder, with a list of all files and their hashes. Large folders of other people's code (`node_modules`, `vendor`, `.venv`) are linked, not copied. In the copy agents may write without asking. At the end the engine compares, runs the project's tests, has a model of another family check the result, and asks once with all changes in view. Where the project allows changes without a question, the finished work goes in without one too, unless it deletes files or would replace what the user changed in the meantime. All files are written or none, files the user changed in the meantime are named, and one click takes everything back.

**Alternatives.** Git worktrees need a repository, leave traces in it and change line endings on Windows. Writing into the folder itself with locks is the fallback when a project is too large to copy: then only one agent writes at a time and every change asks as usual.

**Consequences.** Two agents of a run cannot write to the same file at the same time. A refused result stays for a week and can be asked for again.
