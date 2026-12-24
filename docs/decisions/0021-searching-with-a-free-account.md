# 21. Searching the web with a free account

2026-12-25

**Context.** Agents need to look things up. So far that took a SearXNG server of one's own, and few people run one.

**Decision.**

- Tavily is the second way. It gives 1,000 searches a month without a payment card.
- Its credits are treated like every other allowance: one is held before a search and settled after it. What counts is what Tavily itself says about the account, asked again after an hour at the latest. No number means no search.
- If the user has switched on paying for more at Tavily, the app still stops where the free part ends.
- With both ways set up, the user chooses which comes first. The other one helps out.
- Tavily keeps what is searched for and may use it to get better. So a project marked "Not for training" or "Private" can only use the user's own server.

**Alternatives.** Reading the result pages of a search engine is against their rules, and it breaks whenever a page changes.

**Consequences.** The words a model searches for go to one more company. The setting says so where the key is entered.
