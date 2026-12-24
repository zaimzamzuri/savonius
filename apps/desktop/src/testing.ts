// The few things of a browser that the modules ask for when they are loaded. What is tested here needs no browser.

const nothing = () => {};
const kept = new Map<string, string>();
const give = (name: string, value: unknown) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });

give("addEventListener", nothing);
give("removeEventListener", nothing);
give("document", { addEventListener: nothing, removeEventListener: nothing, hidden: false, documentElement: { dataset: {} } });
give("location", { hash: "", pathname: "/chat", search: "" });
give("history", { replaceState: nothing, pushState: nothing });
give("sessionStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v) });
