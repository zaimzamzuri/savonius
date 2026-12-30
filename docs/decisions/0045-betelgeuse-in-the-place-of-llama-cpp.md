# 45. Betelgeuse in the place of llama.cpp

2026-12-31

**Context.** Betelgeuse is a copy of llama.cpp that was changed for one generation of cards, the RTX 30 series by NVIDIA. It reads the same model files and takes the same settings. Its builds hold code for nothing but those cards.

**Decision.**

- **The user chooses it for each model.** In the settings of a GGUF model stands *Which program runs it*, once Betelgeuse is installed. Without a word from the user it is always llama.cpp.
- **Only where it can run.** *My PCs* offers it on Windows with a card of that generation and a driver that is new enough. The version is fixed, with its fingerprint in [config/betelgeuse.toml](../../config/betelgeuse.toml), and the driver decides which of its two builds comes.
- **llama.cpp stays the ground.** If Betelgeuse is removed, llama.cpp runs its models again. Optimize measures only with llama.cpp. What helps the app itself, such as finding by meaning, always stays there.

**Alternatives.** Taking it by itself on such a card would change how models run without being asked, with a program that is a few weeks old.

**Consequences.** One more program that has to be kept up to date. A setting that only the newest llama.cpp knows has to be left out for it.
