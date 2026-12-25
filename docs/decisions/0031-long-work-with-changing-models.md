# 31. Long work, and models that change in the middle

2026-12-26

**Context.** A long job outgrows the memory of its model, and with free allowances it often outlives the model as well: the next step is done by another one. A model cannot hand its inner state to another model. All that can be passed on is text. The user asked how a session can be kept without glitches when the model changes, and whether hours of work on code hold together.

**Decision.**

- The app holds the session, never the model. Messages, steps, results and files are in its own records, so any model can go on from them.
- What a newcomer has to know stands on a card: the goal, the plan, decisions, what was done, which files were changed, and what failed. Nobody writes that card. The app reads it out of its records, so it is right after every step, after a crash, and at the moment of a change. The same card stands in for the first steps of a job once they had to make room.
- The user can pick another model at any time. It takes over between two steps. Before that the app checks whether the work fits into its memory and whether it has the tools that are needed. If not, nothing changes, and the app says why.
- The first steps of a job are put away when the memory of the model is nearly full. Before they go, the model writes down what it has found out. Nothing is lost: a tool reads on in every earlier result, also in the part that was too long the first time.
- An agent keeps a plan that the user sees in the chat. Limits for one job begin anew with every step of the plan that it finishes, so long work is not cut off, and work that goes in circles is.
- Models sometimes stop in the middle of their own plan. Then they are asked once to go on or to say what they wait for. A question to the user is never pushed aside.
- Every step can be taken back, and a chat can go back to the time before any of its steps or questions, with the files, the words, or both. What programs and Git have changed counts too, because the app compares the files before and after with a copy. Files that somebody else has changed since then stay as they are unless the user says otherwise. What is there now is kept, so going back can itself be taken back.
- A server that refuses the steps another model wrote gets them in another form. So a change of model never ends a job.

The tests change the model at every point of a job: before a step, between steps, while a tool is at work, while an allowance is used up, and after a crash.

**Alternatives.** Asking the old model for a summary before a change needs that model, and the change is often made because it is gone. A summary by a model also leaves things out that the records have. Keeping one model for a whole job would leave the work standing whenever its allowance is used up.

**Consequences.** A newcomer has the facts, but not the thoughts of the one before, so it may look at a file once more. Comparing the files before and after a command takes time in large projects; that can be switched off, and then the app only knows what its own tools have changed.
