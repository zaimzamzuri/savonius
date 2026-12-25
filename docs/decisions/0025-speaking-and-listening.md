# 25. Speaking and listening

2026-12-25

**Context.** Speaking is quicker than typing, and an answer that is read aloud leaves the eyes free. It has to work with every model, cost nothing, and what somebody says must not leave the computer.

**Decision.**

- llama.cpp does both, so nothing new has to be installed ([decision 18](0018-models-on-this-computer.md)). Two small models stand beside the one that answers: one writes down what is said, one reads aloud. [config/small-models.toml](../../config/small-models.toml) names them, with their exact state.
- They work on the processor, so that the graphics card stays free for the model that answers. Only VoxCPM2, which speaks 30 languages, needs the card. It is loaded before the model that answers, and that one takes what is left.
- The window finds out where somebody speaks and has the whole phrase written down again and again: the first time after 1.3 seconds, and then for each 0.7 seconds that are new. The model reads a phrase as a whole and gives no words before its end. In this way the first words are there early, and the last ones are right.
- The words stand in the message, and only the user sends it. What they change belongs to them, and speaking goes on behind it.
- An answer is read while it is written, in pieces of one or two sentences. A piece is made when there are less than ten seconds of sound left, so that little is done in vain when somebody interrupts.
- When somebody seems to speak, the voice becomes softer at once. It stops as soon as their words are there and are not its own. The browser takes most of the echo away, and what is left is compared with what was just read. So a cough or a door does not stop it.
- No sound is kept. The engine takes only the one form in which the window records, because llama.cpp would hand any other file to a program such as ffmpeg.

**Alternatives.** The speech recognition that is built into browsers sends the sound to a server in some of them, [says MDN](https://developer.mozilla.org/en-US/docs/Web/API/SpeechRecognition). Where it can stay on the device, the browser decides which languages there are. A service in the cloud would hear everything, and need an account. whisper.cpp or another program for speech would be one more to bring, to update and to trust. Models that hear and speak by themselves exist, but then only those could be used.

**What was measured.** On a Mac mini with an M1 and 8 GB, on the processor, with recorded sentences, Qwen3-ASR 0.6B and Kokoro:

| | |
|---|---|
| From the first sound to the first words in the message | 1.5 s |
| From the last word to the whole sentence | 0.4 s |
| From Enter to the voice, with a model that answers at once | 1.7 s |
| From an interruption until the voice is silent | 1.6 to 1.7 s |
| Memory while they run | 2.2 GB to listen, 0.9 GB to read |

**Consequences.** Whoever says exactly what was just read is taken for its echo. One or two words that were just read, such as "Green", count as an answer after a short pause. Kokoro knows only English, so with it other answers are not read, and the app says so. A half answer that is thrown away because another model takes over may have been heard already. VoxCPM2 could speak with the voice of any recording, and its makers forbid using it to pass for somebody else. So the app brings four voices that belong to nobody, and has no way to add one.
