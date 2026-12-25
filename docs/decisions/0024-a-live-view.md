# 24. A live view beside the chat

2026-12-25

**Context.** Whoever lets agents build a page wants to see it while it grows, use it, and point at what should be different. So far the user got single pictures from the browser of an agent, and had to describe in words which part they mean.

**Decision.**

- The page does not run in the window of the app. It runs in a hidden Edge or Chrome, as the pages of agents do ([decision 16](0016-a-browser-for-agents.md)), and behind the same gate. The window gets its picture as it changes and sends the mouse and the keys there. So no page ever runs beside the app and its secret, and the view also works where the window is only a page in a browser.
- The user's page is a browser of its own. No agent can use it or read it. While an agent of the chat has a page open, the user sees that one and can only look on.
- While something moves, the pictures have to be quick. As soon as the page rests, there is one sharp picture. Both have exactly as many points as the place has on the screen, so text is as clear as in any browser, and nothing jumps when one follows the other.
- A project of plain pages needs no server. The gate shows its folder to the browsers of this app, under a name such as `tea-shop.localhost`. No port is opened for it. Hidden files and files that usually hold passwords are refused.
- The page is loaded again after files have changed, but not while the user types in it, and not if its own server does that already.
- What the user points at goes into the question as text: name, place in the page, words, look and HTML, and the file it comes from. So every model can work with it, also one that cannot see pictures. What stands in fields is left out.
- There is one live view at a time in the whole app.

**Alternatives.** A frame in the window would run the page beside the app. Many sites refuse to be framed, and nobody could point into such a page. A second web view would tie the core to the desktop program. A tool for tests such as Playwright brings its own browsers and one more language, and only does what can be done with the browser that is there.

**What the browser does not promise.** These were found by running the tests hundreds of times under load. Each has a test, some with a browser that is none (`tools/browser/view_tests.rs`):

- While it makes a sharp picture, it gives the page another size, and afterwards the one from before. A click in that moment lands somewhere else, unless the page has had its exact size from the beginning. A size that is set in that moment is lost, so it is given again.
- A sharp picture causes others in the stream that show nothing new. Whoever takes them for news never comes to rest.
- When the page changes in that moment, there may never be an answer.
- When a page comes just as the stream begins, the stream may stay silent. It is then begun again.
- An answer can overtake what was said before it, and a question to our script can overtake a key.

**Consequences.** A hidden browser takes memory for as long as the view is open, and 20 seconds longer. A page that agents have written runs its scripts as soon as it is shown, and like any page it can load things from the internet and send something there ([Security](../SECURITY.md#the-live-view)). What a browser draws beside its page has to be made once more in the window. That was done for lists, questions and the shape of the pointer, but not for the pickers of dates and colours. There is no sound, and a screen reader is told only the title of the page.
