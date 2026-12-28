# 43. OpenVINO beside llama.cpp on PCs with a chip by Intel

2026-12-28

**Context.** Many PCs have no graphics card but a processor by Intel, often with graphics of its own. Intel makes OpenVINO for exactly those, and publishes many models for it on Hugging Face. The server that belongs to it, OpenVINO Model Server, comes for Windows as one file that needs nothing else, listens where it is told to, and takes a key.

**Decision.**

- **As with MLX** ([decision 42](0042-mlx-beside-llama-cpp.md)): a second program and not a replacement, one click, a fixed version with its fingerprint in [config/openvino.toml](../../config/openvino.toml), and the model decides which program runs it. Both share the code for models that are folders.
- **Only where it helps.** *My PCs* offers it on Windows with a processor or graphics by Intel. Elsewhere llama.cpp is the better choice, and nobody sees a word about OpenVINO.
- **Intel's own server, as it comes.** MLX needed a small server of ours in front of it, this one does not. It gets a new key at every start, over the environment and not over the command line, listens only on this computer, and lets no website ask.
- **Everything is said in the command line.** A file beside a model can tell that server how to run it (`graph.pbtxt`) or name more models to load (`subconfig.json`). The app fetches neither. The first one is not read, because the app says itself what to do, and a folder with the second one is refused.
- **What it leaves unsaid is worked out before.** A question that does not fit into its memory for conversations gets an empty answer from this server, without an error. So the app calculates that memory from the numbers of the model and gives it enough for the longest chat it allows.
- **The graphics part first, and the processor when that fails.** If a model does not start with the graphics by Intel, the app starts it once more with the processor alone, and stays with that until it is closed or a setting changes.
- **Few settings.** OpenVINO finds most of them by itself, so there is nothing for Optimize to try.

**Alternatives.** The library for Python (openvino-genai) would need a Python and a server of our own, as with MLX. The other way to use graphics by Intel is llama.cpp with Vulkan, which the app has already.

**Consequences.** The server answers three harmless questions without a key: which model it has, in which state it is, and whether it should look at its settings again. It says nothing about what was asked. It reads its command line in an old way in which letters beyond A to Z are lost, so the app gives it the second, short name that Windows keeps for such folders. Where a drive has no such names, the app says so and names the way out. JSON without a given form is not enforced by it, so for that the app does not count on such a model.
