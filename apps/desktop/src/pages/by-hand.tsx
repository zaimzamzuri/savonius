// Chat websites that the user works with by hand: what waits for them, what is known about each website, and what was
// taken there.

import { ClipboardPaste, MessageSquare } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { remove } from "../lib/api";
import { useByHand } from "../lib/by-hand";
import { brief, dayOf, plural, took, when } from "../lib/format";
import { Outside } from "../lib/markdown";
import { go } from "../lib/route";
import { change } from "../lib/state";
import type { ByHand, PastErrand, Settings, State } from "../lib/types";
import { Badge, Button, Card, Empty, Input, Link, Loading, Page, Switch, Trouble, ask, attempt } from "../ui";
import { ErrandCard } from "./chat/errand";

type Site = ByHand["websites"][number];

/** A number that is saved when its field is left. An empty field brings the usual one back. */
function Amount({ label, unit, value, save }: { label: string; unit: string; value: number; save: (n: number | null) => Promise<unknown> }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const done = async () => {
    if (text.trim() === String(value)) return;
    if (!(await attempt(() => save(text.trim() === "" ? null : Number(text)).then(() => true)))) setText(String(value));
  };
  return (
    <span className="flex shrink-0 items-center gap-2">
      <Input className="w-24! text-right tabular-nums" inputMode="numeric" aria-label={label} value={text} onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
      <span className="text-[0.8125rem] text-faint">{unit}</span>
    </span>
  );
}

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <div className="grid gap-x-4 gap-y-0.5 sm:grid-cols-[8.5rem_1fr]">
    <dt className="text-soft">{name}</dt>
    <dd className="min-w-0">{children}</dd>
  </div>
);

/** One website. Exported for the tests. */
export function SiteCard({ w, checked, settings }: { w: Site; checked: string; settings: Settings["by_hand"] }) {
  const offer = (on: boolean) => attempt(() => change({ by_hand: { off: on ? settings.off.filter((id) => id !== w.id) : [...settings.off, w.id] } }));
  const forget = async () => {
    const yes = await ask({ title: `Forget your chats at ${w.name}?`, text: `The app no longer knows which chats there belong to your conversations, so the next question begins a new one. The chats themselves stay at ${w.name}. Delete them there if you want.`, yes: "Forget", bad: true });
    if (yes !== null) await attempt(() => remove(`/by-hand/${w.id}/chats`), "Forgotten.");
  };
  return (
    <Card>
      <header className="flex items-start gap-3 px-4 pt-3.5">
        <div className="min-w-0 flex-1">
          <h3 className="text-base">
            {w.name} {w.maker !== w.name && <span className="font-sans text-[0.8125rem] font-normal text-faint">{w.maker}</span>}
          </h3>
          <p className="text-[0.8125rem] text-soft">{w.good_for}</p>
        </div>
        <Button small icon={MessageSquare} disabled={w.off} onClick={() => go(`/chat?model=${w.route_id}`)}>
          Ask there
        </Button>
        <span className="mt-0.5">
          <Switch hideLabel label={`Offer ${w.name} in chats`} on={!w.off} onChange={offer} />
        </span>
      </header>
      <dl className="flex flex-col gap-2.5 px-4 py-3.5 text-[0.8125rem]">
        <Fact name="By the app itself">
          {/* Both mean no. The word only says why. */}
          <Badge tone="warn">{w.automatic === "blocked" ? "Not allowed" : "Not confirmed, so no"}</Badge>
          <p className="mt-1">
            {w.why} <Outside href={w.terms}>Its terms</Outside>
            <span className="text-faint">, looked at on {dayOf(checked)}</span>
          </p>
        </Fact>
        <Fact name="Your words there">{w.training}</Fact>
        <Fact name="Room in a chat">
          <Amount label={`Tokens that a chat at ${w.name} holds`} unit="tokens" value={w.holds} save={(n) => change({ by_hand: { holds: { [w.id]: n } } })} />
          <p className="mt-1 text-faint">{w.holds === w.usual_holds ? w.holds_from : `Set by you. The usual number is ${brief(w.usual_holds)}.`}</p>
        </Fact>
        <Fact name="Free without you">
          {/* On a phone the lines stand further apart, so that a finger finds the right one. */}
          <p className="touch:leading-9">
            {w.ways.length ? "Models of this kind that the app can ask itself: " : "None of your providers has a model of this kind for free right now. "}
            {w.ways.map((m, i) => (
              <span key={m.id}>
                {i > 0 && ", "}
                <Link to={`/chat?model=${encodeURIComponent(m.id)}`}>{m.name}</Link> <span className="text-faint">at {m.provider}</span>
              </span>
            ))}
            {!w.ways.length && <Link to="/providers">Providers</Link>}
          </p>
        </Fact>
        <Fact name="For your programs">
          <code>web/{w.id}</code> as the model, once you have allowed it for a program under <Link to="/settings/api">Settings</Link>.
        </Fact>
        {(w.chats > 0 || w.last) && (
          <Fact name="So far">
            {w.last && (
              <p>
                Last: {ended(w.last)}, {when(w.last.ended_at ?? w.last.created_at)}
              </p>
            )}
            {w.chats > 0 && (
              <p className="flex flex-wrap items-center gap-x-2">
                {plural(w.chats, "chat")} there {w.chats === 1 ? "belongs" : "belong"} to your conversations.
                <button type="button" onClick={forget} className="text-accent hover:underline touch:py-2">
                  Forget {w.chats === 1 ? "it" : "them"}
                </button>
              </p>
            )}
          </Fact>
        )}
      </dl>
    </Card>
  );
}

/** How an errand came out, in a few words. */
export function ended(p: Pick<PastErrand, "status" | "label" | "partial" | "created_at" | "ended_at">): string {
  if (p.status === "EXPIRED") return "nobody came back in time";
  if (p.status === "CANCELLED") return "stopped";
  const model = p.label?.match(/\((.+)\), by hand$/)?.[1];
  return `${p.partial ? "a part of the answer" : "answered"}${model ? ` by ${model}` : ""} after ${took((p.ended_at ?? p.created_at) - p.created_at)}`;
}

export default function ByHandPage({ state }: { state: State }) {
  const { data, error, reload } = useByHand();
  const settings = state.settings.by_hand;
  const name = (id: string) => data?.websites.find((w) => w.id === id)?.name ?? id;
  return (
    <Page
      title="By hand"
      about="Some chat websites are free for people and closed to programs. The app writes the text, you take it there and bring the answer back. It never asks or reads these websites by itself, and no setting changes that."
    >
      {error && <Trouble error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <>
          <section aria-label="Waiting for you" className="flex flex-col gap-3">
            <h2 className="text-lg">Waiting for you</h2>
            {data.errands.map((e) => (
              <ErrandCard key={e.id} e={e} />
            ))}
            {!data.errands.length && (
              <Card>
                <Empty icon={ClipboardPaste} title="Nothing waits">
                  Choose a website below, or as the model of a chat. Your question then waits here and in the chat until you bring the answer.
                </Empty>
              </Card>
            )}
          </section>
          <section aria-label="Websites" className="flex flex-col gap-3">
            <h2 className="text-lg">Websites</h2>
            <p className="max-w-2xl text-sm text-soft">Their answers come as text: they cannot use the app's tools or change your project. How much a free account may ask there is up to each website, and the app cannot see it.</p>
            {data.websites.map((w) => (
              <SiteCard key={w.id} w={w} checked={data.checked} settings={settings} />
            ))}
          </section>
          <section aria-label="Rules" className="flex flex-col gap-3">
            <h2 className="text-lg">Rules</h2>
            <Card className="divide-y divide-line text-sm">
              <div className="flex flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
                <p className="min-w-0 flex-1 basis-72">
                  Begin a new chat there when the old one is nearly full
                  <span className="block text-[0.8125rem] text-faint">The app then writes a text with everything that matters. A new chat never lifts a limit of the website.</span>
                </p>
                <Amount label="How full a chat there may get" unit="%" value={Math.round(settings.full * 100)} save={(n) => change({ by_hand: { full: n === null ? null : n / 100 } })} />
              </div>
              <div className="flex flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
                <p className="min-w-0 flex-1 basis-72">
                  A question waits for you
                  <span className="block text-[0.8125rem] text-faint">After that it is given up. You can ask it again at any time.</span>
                </p>
                <Amount label="Hours that a question waits" unit="hours" value={settings.hours} save={(n) => change({ by_hand: { hours: n } })} />
              </div>
            </Card>
          </section>
          {data.past.length > 0 && (
            <section aria-label="What you took there" className="flex flex-col gap-3">
              <h2 className="text-lg">What you took there</h2>
              <Card>
                <ul className="divide-y divide-line text-sm">
                  {data.past.map((p) => (
                    <li key={p.id} className="flex flex-wrap items-baseline gap-x-4 gap-y-0.5 px-4 py-2">
                      <Link to={`/chat/${p.conversation_id}`} className="min-w-0 flex-1 basis-56 truncate">
                        {p.question || "Files without a question"}
                      </Link>
                      <span className="text-[0.8125rem] text-soft">
                        {name(p.website)}: {ended(p)}
                      </span>
                      <span className="text-[0.8125rem] text-faint">{when(p.ended_at ?? p.created_at)}</span>
                    </li>
                  ))}
                </ul>
              </Card>
            </section>
          )}
        </>
      )}
    </Page>
  );
}
