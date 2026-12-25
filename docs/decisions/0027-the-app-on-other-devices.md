# 27. The whole app on the user's other devices

2026-12-25

**Context.** The user wants the whole app from anywhere, and not only chats. The window can read files and run commands on the PC. So its address must never be one that strangers can call. Until now it opened only on the PC itself, with a secret that changes at every start.

**Decision.**

- Tailscale connects the devices of one person with each other, wherever they are. The app starts its command `tailscale serve`, which passes on what comes to one port of the PC in that network. What it set up belongs to the running command. So nothing stays behind when the app is closed, not even after a crash.
- There is a third door for this, beside the one of the window and the one for other programs. It is closed until the user opens it, it answers only to the name of the PC in the user's own network, and it refuses what Tailscale would let in from the internet (Funnel).
- To be in the same network is not enough. Each device signs in once, with a code that only the PC shows and that holds for ten minutes and five tries. After that it has a key of its own.
- The key goes to a single address of the app, and there each page gets a pass. Passes are kept only in memory, and end with the app, with the door, and when the device is taken off the list, also in the middle of an answer.
- From there everything works as in the window, except what makes sense only in front of the PC, such as opening a folder on its screen, and what could lock the user out or let others in: closing the door, moving it, or making a code for one more device.
- It is the same window on a phone, not a second app. Where the screen is small, the pages are in a bar at the bottom, one thing is shown at a time, a waiting question is one line that leads to it, and nothing has to be hovered over.

**Why a key and a pass.** Browsers [do not keep the cookies of different ports apart](https://www.rfc-editor.org/rfc/rfc6265#section-8.5). A cookie for the whole app would go along with every request to any other service on the same PC. So the key is a cookie for one path and nothing else, and the pages never see it. And to a browser, other PCs in the same network belong to the same site, so the app looks at where a request comes from (`Origin`) before it takes the key.

**Alternatives.** A tunnel with a public address, such as Cloudflare's, lets everybody knock at the door of a program that can run commands, and whoever runs the tunnel can read along. The same goes for a port that is opened in the router, without the tunnel's protection. A library of Tailscale could be built into the app, but it would bring a second language into the build, and a program that the user can update on their own is better for something that keeps strangers out.

**Consequences.** The user needs one more program, on both devices. It is free for personal use. [Not all of it is open source](https://tailscale.com/opensource): its windows on Windows and Mac, and the service that introduces the devices to each other, are not. The certificate makes the name of the PC in that network [public](https://tailscale.com/docs/how-to/set-up-https-certificates). Whoever holds a device that is signed in can do what the user can do at the PC, so a lost phone has to be shut out under *On the go*. The PC has to be on and awake, with the app open.
