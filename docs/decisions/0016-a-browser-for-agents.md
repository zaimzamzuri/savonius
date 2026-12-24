# 16. A browser for agents

2026-12-24

**Context.** The plan asks for three tools: open a page, look at it, use it. A browser is the most powerful thing a model can get here: it is online, it runs other people's scripts, and on a normal PC it is signed in everywhere. At the same time every step costs a request of a small free allowance.

**Decision.**

- The browser that is already there is used: Edge, which comes with Windows, or Chrome and others built like it. Nothing is downloaded and no library was added.
- It starts without a window and with an empty profile that is deleted afterwards. The user's own profile is never touched.
- The app speaks the browser's own protocol (Chrome DevTools) through two private pipes. The usual way, a port on this computer, would let every other program give orders.
- The only way out of the browser is a small gate inside the app. It looks up the names itself and refuses addresses of this computer and the network, also the public ones that IPv6 gives to every device, unless the user listed them. So the rule also holds for scripts, pictures and redirects. It keeps the first address of each name for as long as the browser is open, so a name that changes its address in between gains nothing.
- The list alone opens nothing on this computer to the internet: only a page that is here itself reaches a listed program here. Otherwise any page could use the shop that somebody is building.
- What the browser itself wants to ask its maker goes to a second gate that never opens.
- The page itself stays on the site that was agreed on. Its pictures and scripts may come from others, because hardly any page works without them.
- Models read text, not pictures. What can be used has a number. This works with every model, costs few tokens, and the same number leads to the same thing for the user, who reads "click the button Order" and not a place in pixels.
- One call holds up to twenty steps, and the answer says only what is new.
- A yes for a site covers reading, typing, and links that only open a page of it. Everything else asks every time, because only a person can know what it sets off. The app looks for signs that a step is harmless and not for signs that it is dangerous: a page can make a button look like anything. Sites that the user listed do not ask, except where the project is set to "look only".

**Alternatives.** Playwright or a WebDriver would have brought a second language or a browser of several hundred megabytes. The WebView2 of the app's own window would have tied the core to the window, and a page would run next to the app. Pictures with places to click need a model that sees well and many more tokens.

**Consequences.** Where there is no such browser, the tools are not offered. A page behind a sign-in is out of reach unless the user lets a model type the password, and then the model reads it, so that is not a good idea. A big page can take half a gigabyte of memory while it is open. Some sites refuse browsers without a window. Where a company sends all browsers out another way, past the gate, the tools do not work. Pages are read as the user of an ordinary browser would see them, which leaves out what only a picture shows, such as a drawing on a canvas.
