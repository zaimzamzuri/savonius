# 19. Optimize measures instead of guessing

2026-12-25

**Context.** llama-server has more than two hundred options. A dozen of them decide how fast a model is, and the best values depend on the card, the RAM, the processor and the model together. Advice from the web fits somebody else's PC.

**Decision.**

- The start is llama.cpp's own choice, which already fits the model to the free memory. From there one thing is changed at a time and tried with the real model.
- What counts is a step of an agent: 2,000 tokens read, 200 written new, 200 written again with small changes. The numbers are the server's own.
- Each try has two rounds with different texts. With some settings llama.cpp remembers what it wrote for earlier questions, and the same text again would look far faster than real work is.
- A change stays only if a step takes at least 5% less time, and more than two equal rounds differ from each other. So nothing is kept because of chance.
- The user chooses the goal. *Fastest* looks only at the time. *Balanced* then doubles the memory of the conversation for as long as that costs at most 5%, *Longest memory* for as long as it costs at most 35%.
- Whatever could make answers worse, such as a less exact memory, is never tried. It can be switched on by hand, with a warning beside it.
- Each try is a program of its own with a time limit, and some memory of the card stays free for Windows. Windows itself, the driver and the clock of the card are never touched.
- If another program keeps the card busy, it does not begin, because the numbers would be wrong.
- The result remembers the card, the driver and the version of llama.cpp. If one of them changes, the app offers to measure again.

**Alternatives.** Trying every combination would take hours. llama.cpp's own `llama-bench` does not know the guessing of words ahead, which often helps most with code. A table of good values for each card would be out of date in a month.

**Consequences.** It takes some minutes for each model, and until then no model on this PC answers. The numbers hold for this PC and nothing else, so the app never shows them as a fact about a model.
