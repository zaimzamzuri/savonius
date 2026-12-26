# 22. New versions from inside the app

2026-12-25

**Context.** The first version could only be replaced by hand. Many people never do that, and then faults that are fixed stay with them.

**Decision.**

- Once a day the app reads a small note beside the newest release. The note names the version, what changed in it and in those before it, and the fingerprint of the installer. The user can switch that off.
- The note is signed. The public half of the key is in the app, the other half signs in the release build and nowhere else. First comes the signature, then the note is read, then the installer has to match the fingerprint in it.
- The user reads what is new and clicks once. The app loads the installer, waits until no job, no test, no answer and no work on local models is going on, and lets the installer put the new version in its place and open it again.
- Only a newer version counts.
- After that, one line says that it worked, and what changed since the version before.
- Every release has to do exactly this on a fresh Windows before it is published.

**Alternatives.** The updater that comes with Tauri does the same with a signature for each file, but it knows nothing about jobs at work, and it would give the page a way into the program besides HTTP. Installing without asking would be easier for the user until the day something breaks.

**Consequences.** Without the signing key there are no more updates, so a copy of it has to be kept in a safe place. Version 0.1.0 has no updater, so everybody installs 0.13.0 once by hand. A copy that runs without an installer cannot replace itself and says what to do instead.
