# 32. What a local model has read it does not read twice

2026-12-26

**Context.** Free allowances are counted in tokens, so the app tells a model as little as possible and shortens older parts of a conversation ([9](0009-tokens-are-the-budget.md)). For a model on the user's own computer that is wrong. It has no allowance, but it reads slowly, and llama.cpp [keeps what it has read](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) as long as the next request begins with the same words. Every shortening changes words near the beginning, and then everything after them is read again.

**Decision.**

- For models on the user's own computers the app remembers word for word what they got to read last, and puts the next question at the end of it, with whatever is new since: notes, and changes in the folder.
- Within a job nothing is changed while there is room. When there is none, enough goes at once, so that it does not happen again after the next step.
- Before old steps or messages go, the same model writes down what matters in them. It still has everything in front of it, so it reads one more line instead of all of them once more.
- When something no longer holds, when another model answers, or when the model was loaded anew, the usual short version is told.
- Some chat formats write the finished steps of the last question in another way as soon as the next question comes, such as that of Qwen 3.5. llama.cpp then goes back to a place it has kept, and that one is gone after much work. In that case the short version is told from the start, because it is less to read.
- The places that llama.cpp keeps to go back to take memory. Their size is worked out from the model file, and their number is chosen so that they fit into the RAM for chats.
- Models in the cloud keep the short version, because it saves allowance.

**Measured** on 2026-12-26 with llama.cpp b13692: a recorded job of 40 steps with four questions, and how many tokens the model had to read, with a memory of 16K, 32K and 64K tokens.

| | 16K | 32K | 64K |
|---|---|---|---|
| Format of Qwen 4, before | 129,512 | 122,689 | 111,221 |
| Format of Qwen 4, now | 82,726 | 92,703 | 67,899 |
| Format of Qwen 3.5, before | 130,225 | 123,396 | 111,855 |
| Format of Qwen 3.5, now | 98,756 | 103,827 | 81,809 |

A chat of 60 questions without tools at 16K: 74,889 tokens instead of 418,082.

**Alternatives.** Always sending everything breaks off as soon as the memory is full, and then nothing has been gained. llama.cpp can also [reuse parts that have moved](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md), which is off unless somebody switches it on. It [cannot do that](https://github.com/ggml-org/llama.cpp/blob/master/src/llama-kv-cache.cpp) for models that count more than one position for a token.

**Consequences.** A local model sees more of the older steps than one in the cloud, as long as they fit. What it gets depends on what it has read before, so the same question can look different at two times. It can be switched off under *Settings > Long chats*.
