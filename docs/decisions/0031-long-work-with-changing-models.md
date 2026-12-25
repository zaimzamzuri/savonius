# 31. Long work, and models that change in the middle

2026-12-26

**Context.** A long job outgrows the memory of its model, and with free allowances it often outlives the model as well: the next step is done by another one. A model cannot hand its inner state to another model. All that can be passed on is text. The user asked how a session can be kept without glitches when the model changes, and whether hours of work on code hold together.

**Decision.**

- The app holds the session, never the model. Messages, steps, results and files are in its own records, so any model can go on from them.
- What a newcomer has to know stands on a card: the goal, the plan, decisions, what was done, which files were changed, and what failed. Nobody writes that card. The app reads it out of its records, so it is right after every step, after a crash, and at the moment of a change. The same card stands in for the first steps of a job once they had to make room.
- The user can pick another model at any time. It takes over between two steps. Before that the app checks whether the work fits into its memory and whether it has the tools that are needed. If not, nothing changes, and the app says why.
- When it gets tight, the first steps of a job are put away as a whole. For a model on the user's own computers that is when its memory is nearly full, for one in the cloud at half of it, because there every step costs all of it once more.
- Before the steps go, a model writes down what the job needs from them. It is told what the job is, and it gets the results in full, because what matters can stand in the middle of them. The app keeps these notes word for word and only adds to them. A model that had to copy the old ones each time would lose some of them sooner or later.
- When one step brings more than there is room for, as many results as fit are shown whole. The others wait until the model asks for them again. Results are not cut in the middle to make room, because a model does not know what stands in a gap. The card also says what nobody has seen yet.
- Nothing is lost: a tool reads on in every earlier result, also in the part that was too long the first time.
- An agent keeps a plan that the user sees in the chat. Limits for one job begin anew with every step of the plan that it finishes, so long work is not cut off, and work that goes in circles is.
- Models sometimes stop in the middle of their own plan. Then they are asked once to go on or to say what they wait for. A question to the user is never pushed aside.
- Every step can be taken back, and a chat can go back to the time before any of its steps or questions, with the files, the words, or both. What programs and Git have changed counts too, because the app compares the files before and after with a copy. Files that somebody else has changed since then stay as they are unless the user says otherwise. What is there now is kept, so going back can itself be taken back.
- A server that refuses the steps another model wrote gets them in another form. So a change of model never ends a job.

The tests change the model at every point of a job: before a step, between steps, while a tool is at work, while an allowance is used up, and after a crash.

**Measured** on 2026-12-26 with the real llama.cpp and Qwen3.5 4B: it reads sixteen reports one after the other with room for 12,288 tokens, which is far too little for them, and writes a table of all of them at the end. As long as it had to copy its old notes each time, one of four tables was right. With notes that stay word for word six of six were, each with all sixteen lines and the right order at the top.

**Alternatives.** Asking the old model for a summary before a change needs that model, and the change is often made because it is gone. A summary by a model also leaves things out that the records have. Keeping one model for a whole job would leave the work standing whenever its allowance is used up.

**Consequences.** A newcomer has the facts, but not the thoughts of the one before, so it may look at a file once more. Comparing the files before and after a command takes time in large projects; that can be switched off, and then the app only knows what its own tools have changed.
