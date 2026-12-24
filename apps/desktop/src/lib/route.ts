// The address of the window says what it shows, so Back, Forward and a reload work as everywhere else.

import { store } from "./data";

const plain = (part: string) => {
  try {
    return decodeURIComponent(part);
  } catch {
    // Typed by hand, with a "%" that means nothing.
    return part;
  }
};
export const read = () => {
  const parts = location.pathname.split("/").filter(Boolean).map(plain);
  return { path: location.pathname, page: parts[0] ?? "chat", parts, query: new URLSearchParams(location.search) };
};
export type Place = ReturnType<typeof read>;

const place = store(read());
addEventListener("popstate", () => place.set(read()));

export const usePlace = place.use;
export const here = place.get;

/** The tab an address names. An old or mistyped one leads to the first tab and never to an empty page. */
export const tabOf = <T extends string>(part: string | undefined, tabs: [T, string][]): T => (tabs.find((t) => t[0] === part) ?? tabs[0])[0];

export function go(to: string, replace = false) {
  if (to === location.pathname + location.search) return;
  history[replace ? "replaceState" : "pushState"](null, "", to);
  place.set(read());
}
