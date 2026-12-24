# 18. Models on this computer

2026-12-25

**Context.** Free allowances run out, and some text should not leave the house. Open models are good enough by now for much of the work, and many PCs can run them. But which program runs them, which file to take and what fits into the memory is a science of its own.

**Decision.**

- The engine is llama.cpp, as a program of its own that the app brings along, starts and stops. It runs on cards of NVIDIA, AMD and Intel and on the processor alone, and it can split a model between the card and the RAM.
- Each version of the app has one fixed version of llama.cpp, with the fingerprint of every download. A new one is tried out together with the app.
- Every model runs in a process of its own. If one crashes, neither the app nor another model goes with it.
- The app looks after the memory itself. It reads what is free on the card and in RAM before each start. The first estimate comes from the model's file, later numbers from what llama.cpp really took. Models share the memory as long as they fit; the one that was not used for longest leaves first, and never in mid-answer.
- At least half of the room for an answer is kept for the answer. The rest is the most that a model may think, and less for easy questions. Small models can think in circles until nothing is left.
- To the rest of the app these models are one more provider. So routing, chats, agents, benchmarks and the address for other programs work with them without knowing it.
- Models come from Hugging Face, in a fixed state, with a fingerprint, straight into a folder of the user's choice. That folder is the truth about what is there.

**Alternatives.** Ollama keeps models in a store of its own and hides most of the settings that decide about speed; whoever has it can add its address. llama.cpp's own way to serve several models only looks at the memory of the card, and the app would no longer decide how each one starts. Building llama.cpp into the app would let a crash of a driver end the app, and would need a build for every kind of card. vLLM and similar servers are made for Linux and for models that fit on the card as a whole.

**Consequences.** The first model brings a download of up to 700 MB for the program besides the model itself. A new model that needs a newer llama.cpp has to wait for a new version of the app.
