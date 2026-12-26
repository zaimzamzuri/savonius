# 30. Finding by meaning, on the user's own PC

2026-12-26

**Context.** Notes and places in files were found by their words only. Whoever asks how customers pay does not find the note about invoices that way, and a question in another language finds next to nothing. The user asked for an app that remembers and finds what fits.

**Decision.**

- A small model turns a text into a row of numbers that stands for what it means. Texts that mean the same get similar numbers, in other words and in other languages too. The model is [Qwen3-Embedding 0.6B](https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF): free under Apache 2.0, a download of 610 MB, and its makers write that it knows more than 100 languages.
- It runs on the user's own computers and on the processor, so it takes no room from the large models on the graphics card. No text goes to a service for this. It is a download that the user asks for, and without it everything works by words as before.
- **Notes** are read as soon as nothing else is at work. The ones that go along with a question are those that come close to it, and close to the best of them. A private note has to come closer, because it keeps the whole chat at home.
- **Files** are read only in projects where the user switched that on, because it takes long. It happens in the background and one piece at a time, it stops while a job is at work, and only what is new is read again.
- Both ways of searching are put together. Meaning counts twice as much as words. A name from the code means nothing to such a model, so the two best places by words always keep a place in front. If nothing comes close to a question, only those two come along.
- If the model is not awake within a moment, the words alone have to do. Nobody waits for it.
- **By words alone, a place needs two words of the question** to come along with it, unless the question has a name from the code in it or only one or two words that say something. Nearly every question shares a word with some file, and a small model goes wherever it is pointed. The search that a model starts itself leaves nothing out.
- The numbers are kept in the app's own database, one byte each, and compared by the app itself.

**What was measured,** with the real model on the processor of a Mac with an M1, on 25 and 26 December 2026. The questions are in [tests/fixtures/finding](../../tests/fixtures/finding), and [Tests](../TESTING.md#tests-with-a-real-model-on-this-computer) says how to run this again.

| | By words alone | By meaning too |
|---|---|---|
| The right note, for 55 questions about 30 notes | 8 | 51 |
| The right file of this project among the first six places, for 80 questions | 35 | 69 |
| The 20 of them that were asked in other languages | 2 | 18 |
| The right file for 120 names that stand in one file only | 120 | 119 |
| Places for 20 questions about something else, where none would be right | 39 | 48 |

With one word of the question instead of two, the words alone found the right file for 36 questions, and brought 88 places for the questions about something else.

**What the app says about such places** decides whether a small model runs after them. Qwen3.5 4B was asked two things that have nothing to do with the project: to tidy up the notes of a meeting, and to write two sentences to a neighbour. A file came along that has nothing to do with either. "Parts of the project that may matter here" made it run after that file in 8 of 16 answers, and once it told itself that the user had spoken of the file. With "A search in the project found these places. They may have nothing to do with the question" that happened in 1 of 16, and for two questions about the file itself it used the file in all 16 answers.

**Alternatives.**

- *Numbers from a service in the cloud.* Every piece of every file would use up allowance and leave the PC. The numbers of two models cannot be compared, so whenever a free offer ends, everything would have to be read again.
- *Three words of the question instead of two.* It would bring only 20 wrong places, and find the right file for 31 questions.
- *Meaning alone.* In a trial before that it found only 63 of the 120 names. Adding both lists up without a fixed place for the best words lost 44 of them.
- *[sqlite-vec](https://github.com/asg017/sqlite-vec),* the add-on that turns SQLite into a vector database. It was planned and then left out after measuring version 0.1.9, because the app's own few lines are quicker and nothing has to be built for each system:

  | One question compared with | The app's own code | The function of sqlite-vec | Its own kind of table |
  |---|---|---|---|
  | 1,000 texts | 0.3 ms | 1.9 ms | 1.3 ms |
  | 10,000 texts | 3.3 ms | 12.9 ms | 11.1 ms |
  | 50,000 texts | 17.6 ms | 65.7 ms | 56.0 ms |

**Consequences.** While it works, the small model takes about 1.5 GB of memory, and it usually leaves again ten minutes after its last work. A project the size of this one, 468 files in 4,126 pieces, kept that processor busy for 42 minutes the first time. Of a very large project the newest 50,000 pieces are read. Another model for this would have to read everything once more.
