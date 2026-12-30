# 44. Strata for models that are larger than the card

2026-12-31

**Context.** A mixture of experts uses only a few of its parts for each word. Strata keeps the parts that are asked for most on the graphics card and the rest in RAM, with engines and model files made for that. So a PC with 12 GB on its card runs models of 35 billion parameters and more. It is young and changes every few days, it comes as a program in Python with engines of its own, and only its own setup can bring its models and make them ready.

**Decision.**

- **As with MLX and OpenVINO:** one click, a fixed version with its fingerprint in [config/strata.toml](../../config/strata.toml), and the model decides which program runs it. *My PCs* offers it only where it can run: with a card by NVIDIA from the GTX 10 series on, with one by AMD or an Arc by Intel, and on Macs with macOS 15.
- **A list instead of a search.** Its models are not normal files on Hugging Face. The app has a list of eleven, with their size, licence and what they need, and says for each whether it fits here. What needs more RAM than there is reads from the drive all the time, and the app says that too.
- **Its own setup does the work.** The app starts it without questions, turns what it says into the usual progress, and stops, goes on and gives up as with every download. It is only told what the user chose.
- **One folder for each model.** Everything that belongs to a model, its engine included, lies in `strata/<model>` below the folder for models. So deleting it, or giving it up, removes that folder and nothing else.
- **Made ready again when something changed.** How much a chat remembers, where the model lies and which engine it has stand in a file that only the setup writes. The app notes what a model was made ready for, and lets the setup go over it once more when that no longer holds. It also notes how long each file is, because the setup looks only once whether a file is whole. One that has another length comes again.
- **Few settings.** Strata measures and finds the rest itself, so there is nothing for Optimize to try.

**Alternatives.** Bringing the engines and files ourselves would mean to copy thousands of lines of its setup, and to follow each change. One common folder for all models would save about 1 GB for each engine that two models share, but then nobody could say what may be deleted with one of them.

**Consequences.** What the app checks is Strata's own program. The engines and the model files are checked by that program, with the signed list and the fingerprints that come with it. They come from Strata's releases and from Hugging Face while a model is being made ready, and never while it answers. The server gets a new key at every start and listens only on this computer. Without a card it cannot be tried: what was tried and what was not stands in the [status](../IMPLEMENTATION_STATUS.md#strata-what-was-really-checked).
