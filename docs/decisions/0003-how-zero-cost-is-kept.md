# 3. How zero cost is kept

2026-12-23

**Decision.** Every route gets a cost class (recurring free, unlocked free, temporary free, trial, research only, paid, unknown) and a rule for what happens when the allowance is used up. In strict free mode a route may run only if

- the price of the exact model id is zero, by the provider's own list, read not long ago, or
- the provider states a free allowance for this account that ends with a refusal and not with a bill, and that is still running.

This is checked in the registry, again by the router, and once more by the gateway right before sending, also for a model the user has picked by hand and for requests of other programs. If an answer reports a cost above zero, the route is switched off and the user is told.

**Why so strict?** A model that is not used costs a little quality. A surprise on a card costs trust.

**Consequences.** A provider that hides its prices gives few or no models until somebody checks them. "One small deposit unlocks more" is a mark the user sets on the account, never something the app does.
