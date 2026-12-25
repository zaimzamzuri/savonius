// The way to the engine. The address the window was opened with carries a token behind the "#", which is never sent
// to a server by itself. It is taken out of the address at once and goes along with every call.
//
// On another device of the user there is no such token. Its browser keeps a key that no page can read, and shows it to
// get a token whenever there is none that still counts.

/** This page is on another device of the user, and not on the PC where the app runs. */
export const far = document.documentElement.dataset.door === "away";

let token = (() => {
  const given = location.hash.slice(1);
  if (/^[\w-]{20,}$/.test(given)) {
    sessionStorage.setItem("token", given);
    history.replaceState(null, "", location.pathname + location.search);
  }
  return sessionStorage.getItem("token") ?? "";
})();
const take = (answer: { token: string }) => {
  token = answer.token;
  sessionStorage.setItem("token", token);
};

let entering: Promise<boolean> | null = null;
const enterAgain = () =>
  (entering ??= fetch("/api/enter/again", { method: "POST" })
    .then(async (answer) => {
      if (answer.ok) take(await answer.json());
      return answer.ok;
    })
    .catch(() => false)
    .finally(() => (entering = null)));
/** Signs this device in, with the code that the PC shows. */
export const enter = async (code: string, name: string) => take(await post<{ token: string }>("/enter", { code, name }));

/** Something went wrong, in words for a person, with what to do next. */
export class Problem extends Error {
  constructor(
    readonly kind: string,
    message: string,
    readonly advice = "",
    readonly status = 0,
    readonly retryAt: number | null = null,
  ) {
    super(message);
  }
}

export const asProblem = (e: unknown): Problem =>
  e instanceof Problem ? e : new Problem("window", e instanceof Error ? e.message : String(e));

/** For a form with a field for the key. The usual advice would send people to the page they are on. */
export function atKey(e: unknown): Problem {
  const p = asProblem(e);
  return p.kind === "authentication_failed" ? new Problem(p.kind, p.message, "The key was refused. Check the one you gave here, then try again.", p.status) : p;
}

export async function send(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<Response> {
  const headers: Record<string, string> = {};
  let data: BodyInit | undefined;
  if (body instanceof Blob) {
    data = body;
    headers["content-type"] = body.type || "application/octet-stream";
  } else if (body !== undefined) {
    data = JSON.stringify(body);
    headers["content-type"] = "application/json";
  }
  const ask = () => fetch(`/api${path}`, { method, headers: { ...headers, authorization: `Bearer ${token}` }, body: data, signal });
  let answer: Response;
  try {
    answer = await ask();
    if (answer.status === 401 && far && (await enterAgain())) answer = await ask();
  } catch (e) {
    if (signal?.aborted) throw e;
    throw new Problem("offline", "The app's engine does not answer.", "It may have been closed. Start the app again.");
  }
  if (answer.ok) return answer;
  const error = ((await answer.json().catch(() => null)) as { error?: Record<string, unknown> } | null)?.error ?? {};
  throw new Problem(
    String(error.kind ?? "unknown"),
    String(error.message ?? `The engine answers with an error (${answer.status}).`),
    String(error.advice ?? ""),
    answer.status,
    typeof error.retry_at === "number" ? error.retry_at : null,
  );
}

export async function call<T = void>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const text = await (await send(method, path, body, signal)).text();
  return (text ? JSON.parse(text) : undefined) as T;
}

export const get = <T>(path: string, signal?: AbortSignal) => call<T>("GET", path, undefined, signal);
export const post = <T = void>(path: string, body: unknown = {}) => call<T>("POST", path, body);
export const patch = <T = void>(path: string, body: unknown) => call<T>("PATCH", path, body);
export const put = <T = void>(path: string, body: unknown) => call<T>("PUT", path, body);
export const remove = (path: string) => call("DELETE", path);

export const query = (values: Record<string, string | number | boolean | null | undefined>) => {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(values)) if (v !== null && v !== undefined) q.set(k, String(v));
  const text = q.toString();
  return text ? `?${text}` : "";
};

/** Every event of a stream, until it ends. */
export async function* lines(answer: Response): AsyncGenerator<{ event: string; data: unknown }> {
  const reader = answer.body!.pipeThrough(new TextDecoderStream()).getReader();
  let text = "";
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      text += value;
      let end: number;
      while ((end = text.indexOf("\n\n")) >= 0) {
        const one = text.slice(0, end);
        text = text.slice(end + 2);
        let event = "message";
        let data = "";
        for (const line of one.split("\n")) {
          if (line.startsWith("event: ")) event = line.slice(7);
          else if (line.startsWith("data: ")) data += line.slice(6);
        }
        if (data) yield { event, data: JSON.parse(data) };
      }
    }
  } finally {
    reader.cancel().catch(() => {});
  }
}

const blobs = new Map<string, Promise<string>>();
/** A file that belongs to the app, as an address an image can use. */
export function fileUrl(id: string): Promise<string> {
  let found = blobs.get(id);
  if (!found) {
    found = send("GET", `/files/${id}`).then(async (r) => URL.createObjectURL(await r.blob()));
    found.catch(() => blobs.delete(id));
    blobs.set(id, found);
  }
  return found;
}

export async function save(path: string, name: string) {
  const blob = await (await send("GET", path)).blob();
  saveText(blob, name);
}
export function saveText(content: Blob | string, name: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(typeof content === "string" ? new Blob([content], { type: "text/plain" }) : content);
  link.download = name.replace(/[\\/:*?"<>|]+/g, " ").trim() || "file";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
}
