# 2. SQLite, and allowances counted from a ledger

2026-12-23

**Context.** One user, one computer, many small writes, and allowances that must never be overdrawn by two agents at the same time.

**Decision.** SQLite in WAL mode with foreign keys, one writer and several readers, migrations from the first version. A copy of the file is made before a migration. What is left of an allowance is always worked out from the rows of `quota_reservations`: a request holds the most it can use, in the same transaction that checks all windows at once (minute, five hours, day, week, whole promotion), and settles with the real numbers. What a provider reports about itself can lower our numbers or correct them, because other programs may use the same account.

**Alternatives.** A counter for each window is faster and drifts: after a crash, a retry or a clock change nobody can say what it should be. A server database is one more thing to install.

**Consequences.** A hold that a crash left behind is given back after a while. If a provider does not say what a request used, the estimate stays booked and is marked as estimated, never as zero.
