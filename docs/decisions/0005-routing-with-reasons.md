# 5. Routing: reasons first, then points

2026-12-23

**Decision.** First every route is asked for reasons against it: price, account, privacy, tools, pictures, window, allowance, a pause after an error. Only what has none is compared. The points are ability for this kind of task, what is left, reliability, speed and room, with weights for each mode that the user can change. No model is asked which model to use.

- An easy task needs a good enough model, not the best one: above a certain ability more of it counts nothing. That keeps the strong, scarce models for hard work, and the last quarter of their allowance is only for hard tasks.
- Ability starts as a guess (`config/priors.toml`, shown as a guess) and moves towards what was measured on this computer. Eight measurements weigh as much as the guess.
- The reasons, the points and the best three others are kept with each request, so "Why this model?" has an answer.

**Alternatives.** Going round in circles is simple and wastes the best models on small talk. A model as a router costs allowance for every question.
