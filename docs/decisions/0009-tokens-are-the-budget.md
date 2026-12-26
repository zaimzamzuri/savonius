# 9. What a model gets to read

2026-12-23

**Decision.** Free allowances are counted in tokens, so everything a model does not need is left out:

- Descriptions of tools are sent in groups. The words of the question open a group, and the model can ask for another one.
- Of older turns only the words are kept, not what tools said. Longer conversations are summed up in the background by a small model.
- Places in the project that fit the question are found by a word search (SQLite FTS5) and sent as file and line. A model without tools gets the text itself. Since version 0.13.0 a place needs two words of the question for that ([decision 30](0030-finding-by-meaning.md)).
- The order of everything that stays the same never changes, so that providers can reuse what they have read before.
- An agent of a team gets its own task and the reports it depends on, nothing else.

**Alternatives.** Search by meaning needs an embedding model, which would cost allowance or a large download. It can be added next to the word search later.
