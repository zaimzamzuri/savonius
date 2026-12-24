# 12. Tests graded by fixed rules, with a budget of their own

2026-12-24

**Context.** The router needs to know what a free model can really do. Published rankings measure other versions of a model at other providers, and the same open model can be cut down, shortened or slower at one provider than at another. A model that judges answers costs allowance, has favourites and changes over time. And every test takes a request that the user could have used.

**Decision.**

- Tests are data ([config/benchmarks.toml](../../config/benchmarks.toml)): 36 questions in 18 groups. The user can change them or add their own in the window. A changed question gets a new version, and results of older versions no longer count.
- Every answer is checked by a fixed rule: a number, an exact text, JSON values, rules about form, or a set of words. Queries are run in a throwaway database that can only read, and patterns are run against examples. The expected answers were worked out by a program, and an automatic test gives every question one right and one wrong answer.
- Tools in tests are played: a right call gets a written answer, a wrong one an error. Six things are marked apart, with these weights: right tool 25, right details 25, gets there 20, uses results 15, several at once 10, goes on after an error 5. Only what a test asks for is marked.
- Tests have their own budget: 40 requests a day for each account, and half of every daily or longer allowance stays with the user. Accounts are tested side by side, with one question at a time to each. While the user has a request on its way, tests stand back. All three numbers are settings.
- A provider that fails is not the model's fault. Such tests are left out and named with the reason. An empty answer or a refusal is the model's doing and counts as wrong.
- Results belong to a route: this model at this provider. The router starts with a careful guess, moves it by what the same model did elsewhere, and trusts most what it did here. How much of a mark is measured is always shown.
- All tests are asked the same way: no temperature, medium thinking. Practice answers are never measured.

**Consequences.** Marks say how a model did on these questions from this computer, and nothing more. One question of a kind is a first look, so few tests move the router only a little, and the table sorts models with few tests lower. Rules cannot judge style, taste or long texts: the translation tests check facts and language, not beauty. Building large projects is not measured. A provider that switches a model behind the same name is noticed only at the next test.
