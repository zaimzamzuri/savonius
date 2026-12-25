// What the window is shown on: a PC, or the phone of the user.

import { useSyncExternalStore } from "react";

// The tests have no screen.
const watch = (query: string) => (typeof matchMedia === "function" ? matchMedia(query) : null);
// The same as "tight" in the classes.
const narrow = watch("(width < 40rem), (height < 30rem)");
const finger = watch("(pointer: coarse)");

const follow = (changed: () => void) => {
  narrow?.addEventListener("change", changed);
  return () => narrow?.removeEventListener("change", changed);
};
/** There is room for one thing at a time. */
export const useSmall = () => useSyncExternalStore(follow, () => narrow?.matches ?? false, () => false);
/** The keys come up on the screen when a field gets the focus, and cover half of it. */
export const byTouch = () => finger?.matches ?? false;
