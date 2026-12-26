# 40. A video editor that models can read

2026-12-27

**Context.** Most of the work on a video is dull: taking out pauses and ums, cutting it for telephones, writing subtitles. A model could do that if it knew what is in the video. Most models cannot watch one, and those that can need a great part of an allowance for a few minutes.

**Decision.**

- **A video is a text to the model.** It reads one list of all clips, titles and sounds, every line that is said with its time, and one sentence about each scene. That costs little, and every model that can use tools can work with it, also a small one at home. All times are plain seconds: a small model that read "0:12.30" wrote "12:30".
- **The editor and the models change the same thing.** There is one list of things that can be done with a film (`film/change.rs`). The buttons of the window send them, and so does the one tool for changes. What belongs together is one step, and either all of it happens or nothing.
- **Every state is kept as a whole,** up to 200 of them. Going back is only a matter of a number, for the user's own steps as for those of a model.
- **The user's files are only read.** The film is a list of parts of files. The window plays small copies that the app makes for itself. The finished video is made from the real files, under a name that is still free. Only the user can order it.
- **Pauses are found by loudness, ums by words.** The model that listens hears words well, but it says too early when one ends. Where it is quiet can be measured exactly. So cuts always lie in silence, and the words only tell which sound was an um.
- **FFmpeg cuts,** the program that nearly every video tool is built on. The app takes the build of the [Jellyfin project](https://github.com/jellyfin/jellyfin-ffmpeg), because it is the same version for Windows and for Macs and is well looked after. It is under the GPL, as a program of its own that the app starts. Like the others it comes in one fixed version with a fingerprint.
- **Whisper large v3 turbo writes down the words** (MIT). It runs in the program that also makes the sounds ([decision 39](0039-pictures-and-sounds.md)), gives the time of every word, and also writes "um", which most others leave out.
- **The preview is made by the browser part** of the window from the small copies. Nothing has to be calculated after a change, so one sees it at once.

**Alternatives.** [FableCut](https://github.com/ronak-create/FableCut) (MIT) has the same idea and was the first plan. It is one large file that needs Node.js and a server without a sign-in, and its instructions for models alone would fill the memory of a small one. What it does well was kept: one file for the project, one step for each change of a model, and a little quiet beside every phrase. Remotion wants money from companies. Models that watch whole videos would be right more often about what can be seen, but would only work with a few services.

**Consequences.** A model can miss what happens between two stills, so the user should watch the film before it is made. The language that is spoken has to be named, because the program does not find it out. There is one row of pictures and no transitions. What a device from elsewhere can do is cut: files are chosen at the computer's own folders, and the finished video stays there.
