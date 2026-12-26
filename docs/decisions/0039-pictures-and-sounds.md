# 39. Pictures, videos, music and sounds

2026-12-26

**Context.** Work often needs a picture, a clip, a song or a sound. Services that make them cost money or have small free allowances, and they see what is asked. Open models can do it on a computer at home. Most of them come as Python projects with many gigabytes of packages, which nobody wants to look after.

**Decision.**

- **Two programs without Python.** [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT) makes what can be seen, [audio.cpp](https://github.com/0xShug0/audio.cpp) (Apache-2.0) what can be heard. Both are built on the same library as llama.cpp and run on NVIDIA, AMD and Intel cards and on Macs. As with llama.cpp ([decision 18](0018-models-on-this-computer.md)) the app brings one fixed version of each and compares its fingerprint.
- **Only models that are open and free, also for work.** The licence was read at the source for each. That leaves out many well-known ones, because their terms forbid commercial use or set conditions on who may use them.
- **One start for each piece.** The program is started with everything it needs, makes one thing and ends. There is no server, no port and no key, all memory is free again at once, and *Stop* ends a program instead of asking it politely. It has to load its model each time: on the Mac here nine of the 85 seconds that a picture took.
- **One thing at a time.** Two of these models beside each other would fight for the graphics card and both be slower. What waits stands in the database. After a restart nothing begins by itself, because the user may be doing something else with the card by then.
- **The card is lent.** Models that answer finish their work and leave, and none is loaded until the piece is done. If the user asks a local model something in the meantime, it says what it is waiting for.
- **What is known about a model is data.** [config/media.toml](../../config/media.toml) names the files, the values a user can change with their limits, and where the program takes each of them. The form in the window and the tools for the models are both built from it.
- **A chat orders, and the computer makes.** Any model that can use tools gets five small ones. It learns that the piece is done and with which seed. The picture itself does not go to it. The user sees it below the answer.
- **The gallery owns the files.** They stay when the chat is deleted, and they are deleted in one place.
- **Speech needs nothing new.** The voices that read answers aloud ([decision 25](0025-speaking-and-listening.md)) also read a text into a file.

**Alternatives.** ComfyUI can do more and is what many people know, but it is a Python program with a world of its own to learn and to keep up to date. A server for each program would save loading the model for the next piece, and would hold the memory in the meantime. Free services in the cloud for pictures exist, but their terms and allowances change often, and this kind of work fits well on a computer at home.

**Consequences.** The models are large: about 30 GB for one of each kind. A model for videos or music wants a graphics card with 8 GB, and a Mac with 8 GB is too small for both. How long something takes depends on the card, so the app only says how long each piece took. Changing a picture that is there already, and longer clips, are not possible yet.
