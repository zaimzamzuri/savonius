// The first thing another device of the user sees: it has to be let in, once.

import { KeyRound } from "lucide-react";
import { useState } from "react";
import { type Problem, asProblem, enter } from "./lib/api";
import { Button, Field, Input, Trouble } from "./ui";
import { Rotor } from "./ui/rotor";

/** What this device could be called. The user can change it. */
export function guess(agent: string, touch: number): string {
  if (/iPhone/.test(agent)) return "iPhone";
  // An iPad says that it is a Mac, but no Mac has a screen that can be touched.
  if (/iPad/.test(agent) || (/Macintosh/.test(agent) && touch > 1)) return "iPad";
  if (/Android/.test(agent)) return /Mobile/.test(agent) ? "Android phone" : "Android tablet";
  if (/CrOS/.test(agent)) return "Chromebook";
  if (/Macintosh/.test(agent)) return "Mac";
  if (/Windows/.test(agent)) return "Windows PC";
  return /Linux/.test(agent) ? "Linux PC" : "";
}

/** The code came along when the picture on the PC was read with the camera. */
const given = () => (/^#[a-z0-9]{8}$/i.test(location.hash) ? location.hash.slice(1) : "");

export function Enter() {
  const [code, setCode] = useState(given);
  const [name, setName] = useState(() => guess(navigator.userAgent, navigator.maxTouchPoints));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const go = async () => {
    setBusy(true);
    setError(null);
    try {
      await enter(code, name);
      history.replaceState(null, "", location.pathname + location.search);
      location.reload();
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <main className="grid h-full place-items-center overflow-y-auto px-5 py-8">
      <form
        className="flex w-full max-w-sm flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
      >
        <Rotor size={40} turning={busy} />
        <div>
          <h1 className="text-2xl">Sign in on this device</h1>
          <p className="mt-1 text-sm text-soft">In the app on your computer, open On the go and let a device in. It shows a code. You do this once on each device.</p>
        </div>
        <Field label="Code">
          {(id) => <Input id={id} autoComplete="one-time-code" autoCapitalize="none" autoCorrect="off" placeholder="xxxx-xxxx" value={code} onChange={(e) => setCode(e.target.value)} className="font-mono tracking-widest" />}
        </Field>
        <Field label="Name of this device" note="So that you know it in the list on your computer.">
          {(id) => <Input id={id} autoComplete="off" maxLength={60} value={name} onChange={(e) => setName(e.target.value)} />}
        </Field>
        {error && <Trouble error={error} />}
        <Button type="submit" kind="main" icon={KeyRound} busy={busy} disabled={!code.trim()}>
          Sign in
        </Button>
      </form>
    </main>
  );
}
