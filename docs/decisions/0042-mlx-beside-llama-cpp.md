# 42. MLX beside llama.cpp on Macs

2026-12-28

**Context.** llama.cpp runs open models on every computer of the user ([decision 18](0018-models-on-this-computer.md)). For its own chips Apple makes MLX, and many models are published for it on Hugging Face, some of them only there. MLX is a library for Python, and the server that comes with it is meant for trying things out: it answers everybody, fetches pictures from any address, and loads whatever model a question names, from the internet if need be.

**Decision.**

- **A second program, not a replacement.** On a Mac with a chip by Apple the page *My PCs* offers MLX as well. Everything else stays with llama.cpp, also there: speech, finding by meaning, pictures, Optimize.
- **The model decides.** A model for MLX is a folder, one for llama.cpp a file. The app sees what it is and starts the right program. In chats, teams and for other PCs both are the same kind of model.
- **Installed like llama.cpp.** The app brings a Python of its own, MLX, mlx-lm and what they need: fixed versions, each file with its size and fingerprint in [config/mlx.toml](../../config/mlx.toml), into one folder of the app. Nothing of the user's own Python is used or changed, and no installer of packages runs.
- **A small server of our own** stands between the app and MLX ([serve.py](../../crates/local/src/mlx/serve.py)). It uses mlx-lm for the work, but answers only this app, only on this computer and only with the one model it was started with. It speaks as llama-server does, so the app has one way to speak with both. As llama.cpp does, it also takes a call of a tool from a small model that forgets the tags around it.
- **No programs out of models.** A model that brings Python of its own is refused before it is loaded.
- **Known before it is downloaded.** The kinds of models that this MLX can run stand in the same file. The search shows only those, and any other one is refused with a reason.
- **Texts only.** Models for MLX see no pictures here. The same model as a file for llama.cpp does.
- **Few settings.** MLX always works with the whole graphics part, so there is nothing for Optimize to try. How much a conversation remembers goes by the memory of the Mac, and by what is free when the model is loaded. Whoever sets it has the last word.

**Alternatives.** Asking the user to install Python and mlx-lm would be the end of "one click". The server of mlx-lm without changes would give every web page in a browser a way to the model. LM Studio and Ollama run MLX too, and whoever has one of them can add its address.

**Consequences.** MLX brings about forty packages of other people, which run with the rights of the user as llama.cpp does. Our server uses inner parts of mlx-lm, so a newer version has to be tried out together with the app. MLX needs macOS 15 and the graphics part of the chip. With the processor alone even a very small model gave no answer in fifteen minutes, so the app does not start it there.
