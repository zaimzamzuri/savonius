# 38. The app on a Mac

2026-12-26

**Context.** The engine ran on a Mac before, but keys had no safe place there, the app could not read what the computer has, and there was no package. A Mac with a chip by Apple has one memory for everything, and its graphics part works in it, so it runs fairly large models. A signature that macOS trusts costs money every year, and this project spends none.

**Decision.**

- **Apple's own chips, and macOS 15 or newer.** Every one of these Macs can have that version for free. In older ones the web part lacks things that the window is built on.
- **One keychain entry for all keys.** macOS asks the user for each entry that another program has made, and without a paid signature every new version counts as another program. With one entry that is one question instead of eleven. The entry belongs to the version that made it: a new version reads the old one, writes its own, and only then takes the old one away. Nothing is written when reading did not work. An update from inside the app hands the keys over, so nothing is asked at all.
- **One memory.** What the graphics part takes is gone for all others, so it is counted once. The app asks Metal how much of it a program may use. macOS packs what programs hold and do not use, and how much it gains that way counts as free, with care. A large model that fits can still be slow there, because every word is read from this memory: whether it is fast enough is worked out from the chip.
- **What the app has started ends with it.** Windows takes care of that. On a Mac a small shell waits beside the app. When the app is gone, also after a crash, it ends the programs that are left, such as a model with several gigabytes.
- **Installed in one line.** The line loads the zip file, compares its fingerprint, looks whether the app in it is whole, and puts it into Applications. macOS marks what a browser has loaded and refuses it without a paid signature. What the line loads has no such mark.
- **Updated in the same way as on Windows:** the same note with the same signature, one click, never in the middle of work. The new app is laid beside the old one and takes its place in one step.
- **Words that fit both.** The window says "this computer" and "when I sign in". What exists only on one system is only shown there.

**Alternatives.** Paying for a signature would take the questions of macOS away. The [App Store](https://developer.apple.com/app-store/review/guidelines/) only takes apps that stay in a sandbox and bring no programs later on, and this one starts Git, tests and llama.cpp. Macs with an Intel chip run models slowly, Apple gives them no new versions any more, and there is none here to try the app on.

**Consequences.** After an update with the line instead of the click, macOS asks once for the password of the Mac before the app may read its keys. It may also ask again whether the app may talk to the local network. Whoever loads the zip file with a browser has to allow the app in the settings of macOS first. Administrator rights for one chat and the button for the firewall are only there on Windows. GitHub installs, opens, updates and removes every packed app on a Mac, as it does on Windows.
