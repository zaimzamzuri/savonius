// What agents search the web with: a free account at Tavily, a SearXNG server of the user's own, or both.

import { KeyRound, RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import { type Problem, asProblem, post, remove } from "../lib/api";
import { useData } from "../lib/data";
import { number, percent, when } from "../lib/format";
import { Outside } from "../lib/markdown";
import type { WebSearch as Found } from "../lib/types";
import { Button, Field, IconButton, Input, Loading, Meter, Notice, Trouble, ask, attempt } from "../ui";

function Connect() {
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      await post("/web-search/key", { key: key.trim() });
      setKey("");
    } catch (e) {
      setError(asProblem(e));
    }
    setBusy(false);
  };
  return (
    <>
      <Field
        label="Key for Tavily"
        note={
          <>
            Free: 1,000 searches a month without a card. When they are used up, searching stops until the next month. You make the key at <Outside href="https://app.tavily.com">app.tavily.com</Outside>. It goes into your system's own safe for passwords.
          </>
        }
      >
        {(id) => (
          <div className="flex gap-2">
            <Input id={id} type="password" autoComplete="off" placeholder="tvly-…" value={key} onChange={(e) => setKey(e.target.value)} onKeyDown={(e) => e.key === "Enter" && key.trim() && !busy && void connect()} className="max-w-96" />
            <Button icon={KeyRound} busy={busy} disabled={!key.trim()} onClick={connect}>
              Connect
            </Button>
          </div>
        )}
      </Field>
      {error && <Trouble error={error} />}
    </>
  );
}

/** Exported for the tests. */
export function Account({ t }: { t: NonNullable<Found["tavily"]> }) {
  const [busy, setBusy] = useState(false);
  const check = async () => {
    setBusy(true);
    await attempt(() => post("/web-search/check"));
    setBusy(false);
  };
  const forget = async () => {
    const yes = await ask({ title: "Remove the key for Tavily?", text: "It is deleted from this computer. Your account there stays as it is.", yes: "Remove", bad: true });
    if (yes !== null) await attempt(() => remove("/web-search/key"), "Removed.");
  };
  const share = t.limit ? t.left / t.limit : null;
  return (
    <>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="min-w-56 flex-1">
          <div className="text-sm">
            Tavily <span className="text-faint">…{t.hint}</span>
          </div>
          <div className="text-[0.8125rem] text-faint">
            {t.limit === null ? "Tavily does not say how many searches this account has, so none is made." : `${number(t.left)} of ${number(t.limit)} free searches left this month`}
            {t.checked_at > 0 && `, asked ${when(t.checked_at)}`}
          </div>
        </div>
        {share !== null && <Meter left={share} label={`${percent(share)} left`} className="w-40" />}
        <span className="flex items-center gap-1">
          <IconButton small icon={RefreshCw} label="Ask Tavily again" disabled={busy} onClick={check} />
          <IconButton small icon={Trash2} label="Remove the key" onClick={forget} />
        </span>
      </div>
      {t.problem && <Notice tone="bad">{t.problem}</Notice>}
      {t.charges && <Notice tone="warn">Pay as you go is switched on in this account. The app stops when the free searches are used up. Another program with the same key may go on and cost money.</Notice>}
    </>
  );
}

export function WebSearch() {
  const { data, error, reload } = useData<Found>("/web-search", "search", "settings");
  return (
    <div data-row className="flex flex-col gap-2.5 border-b border-line px-4 py-3">
      <div>
        <div className="text-sm">Web search</div>
        <div className="max-w-xl text-[0.8125rem] text-faint">
          What agents look things up with. Tavily gets the words that are searched for and nothing else of your chat. It keeps them and may use them to get better, so projects marked “Not for training” or “Private” never search there.
        </div>
      </div>
      {error ? <Trouble error={error} retry={reload} /> : !data ? <Loading /> : data.tavily ? <Account t={data.tavily} /> : <Connect />}
    </div>
  );
}
