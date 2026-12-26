// My PCs: this one and those that help it, each with its models, who does what, and this one as a helper of another.

import { Monitor, PcCase, Plus, RefreshCw, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { post, remove } from "../../lib/api";
import { useData } from "../../lib/data";
import { moment } from "../../lib/format";
import { HERE, type Local, OnPc, changeLocal, hardware, models, there, topicOf, useAt, usePcs } from "../../lib/pcs";
import { go, usePlace } from "../../lib/route";
import type { About, Helper, PcsView, State } from "../../lib/types";
import { Button, Card, Dot, Field, Input, Link, Loading, Notice, Page, Tabs, type Tone, Trouble, ask, attempt, cx } from "../../ui";
import { Models } from "../local";
import { AddPc } from "./add";
import { Help } from "./help";
import { Work } from "./work";

const STATES: Record<Helper["state"], [Tone, string]> = { on: ["good", "Is there"], looking: ["warn", "The app is looking for it"], off: ["plain", "Is away"] };

/** One PC among the others. A click shows what is on it. */
export function PcCard({ name, about, state, here, chosen, to }: { name: string; about: About; state: Helper["state"]; here?: boolean; chosen: boolean; to: string }) {
  const Glyph = here ? Monitor : PcCase;
  const [tone, word] = STATES[state];
  return (
    <Link
      to={to}
      aria-current={chosen ? "page" : undefined}
      className={cx("flex min-w-0 items-start gap-3 rounded-xl border bg-panel px-4 py-3 text-text no-underline shadow-card transition-colors", chosen ? "border-accent" : "border-line hover:border-strong")}
    >
      <Glyph size={18} strokeWidth={1.7} aria-hidden className={cx("mt-0.5 shrink-0", state === "off" ? "text-faint" : "text-accent")} />
      <span className="min-w-0 flex-1 text-sm">
        <span className="flex items-center gap-2 font-medium">
          <span className="truncate">{name}</span>
          {!here && <Dot tone={tone} pulse={state === "looking"} label={word} />}
        </span>
        {here && <span className="block text-[0.8125rem] text-faint">{HERE.title}</span>}
        {state === "on" ? (
          <>
            <span className="block text-[0.8125rem] text-soft">{hardware(about.machine)}</span>
            <span className="block text-[0.8125rem] text-soft">{models(about)}</span>
          </>
        ) : (
          <span className="block text-[0.8125rem] text-faint">{word}</span>
        )}
      </span>
    </Link>
  );
}

function Row({ v, id, onAdd }: { v: PcsView; id: string | null; onAdd: () => void }) {
  return (
    <nav aria-label="Your PCs" className="grid grid-cols-[repeat(auto-fill,minmax(min(13rem,100%),1fr))] gap-3">
      <PcCard here name={v.here.name} about={v.here} state="on" chosen={id === null} to="/pcs" />
      {v.helpers.map((h) => (
        <PcCard key={h.id} name={h.name} about={h.about} state={h.state} chosen={id === h.id} to={`/pcs/${h.id}`} />
      ))}
      <button type="button" onClick={onAdd} className="flex min-w-0 items-start gap-3 rounded-xl border border-dashed border-strong px-4 py-3 text-left transition-colors hover:border-accent hover:bg-sunken">
        <Plus size={18} strokeWidth={1.7} aria-hidden className="mt-0.5 shrink-0 text-accent" />
        <span className="min-w-0 text-sm">
          <span className="block font-medium">Add a PC</span>
          <span className="block text-[0.8125rem] text-soft">Another PC of yours runs models for this one, at the same time.</span>
        </span>
      </button>
    </nav>
  );
}

/** The two numbers that this PC has in its settings. Exported for the tests. */
export function Rules({ local }: { local: Local }) {
  const at = useAt();
  const one = (key: "idle_minutes" | "optimize_minutes", label: string, note: string) => (
    <Field label={label} note={note}>
      {(id) => (
        <span className="flex items-center gap-2">
          <Input
            // A change from elsewhere has to be seen.
            key={local[key]}
            id={id}
            type="number"
            min={0}
            defaultValue={local[key]}
            className="w-24!"
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
            onBlur={(e) => {
              const [field, typed] = [e.currentTarget, e.currentTarget.value.trim()];
              if (typed === String(local[key])) return;
              void attempt(() => changeLocal(at, { [key]: typed === "" ? null : Number(typed) }).then(() => true)).then((saved) => {
                if (!saved) field.value = String(local[key]);
              });
            }}
          />
          <span className="text-[0.8125rem] text-faint">minutes</span>
        </span>
      )}
    </Field>
  );
  return (
    <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
      {one("idle_minutes", "Take a model out of the memory after", "When nobody asked it anything for so long. 0: it stays until you stop it.")}
      {one("optimize_minutes", "Time for Optimize", "The most it takes for one model.")}
    </div>
  );
}

/** Another PC, whatever state it is in. */
function Other({ h, brand, onAdd }: { h: Helper; brand: string; onAdd: () => void }) {
  const at = useAt();
  const { data } = useData<{ now: Local }>(h.state === "on" ? `${at.base}/settings` : null, topicOf(at));
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    await attempt(() => post("/pcs/look"));
    setBusy(false);
  };
  const forget = async () => {
    const yes = await ask({
      title: `Remove ${h.name}?`,
      text: `It then no longer runs models for this computer. Its models and settings stay there. To use it again, the two have to be paired once more.`,
      yes: "Remove",
      bad: true,
    });
    if (yes === null) return;
    const gone = await attempt(() => remove(`/pcs/${h.id}`).then(() => true), `${h.name} is no longer one of your PCs here.`);
    if (gone) go("/pcs");
  };
  return (
    <>
      {h.state === "looking" && <Notice>The app is looking for {h.name}.</Notice>}
      {h.state === "off" && (
        <Notice
          tone="warn"
          action={
            <Button small icon={RefreshCw} busy={busy} onClick={look}>
              Look for it
            </Button>
          }
        >
          {h.why} {h.seen_at && `It was last here ${moment(h.seen_at)}.`}
          <div className="text-soft">
            Until it is back, other models do its work. If it is on and is still not found,{" "}
            <button type="button" className="text-accent underline-offset-2 hover:underline" onClick={onAdd}>
              pair it again
            </button>
            . Everything about it stays.
          </div>
        </Notice>
      )}
      {h.state === "on" && (data ? <Models brand={brand} local={data.now} /> : <Loading />)}
      <section aria-label={`About ${h.name}`} className="flex flex-col gap-3">
        <h2 className="text-base">About {h.name}</h2>
        <Card className="flex flex-col gap-4 p-4 text-sm">
          {data && <Rules local={data.now} />}
          <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
            <p className="min-w-56 flex-1 text-[0.8125rem] text-faint">
              At {h.address}, paired {moment(h.created_at)}
              {h.about.version && `, with version ${h.about.version} of the app`}. It gets the text of a task and gives back the answer. Your files, commands, keys and chats stay on this computer.
            </p>
            <Button small kind="bad" icon={Trash2} onClick={forget}>
              Remove {h.name}
            </Button>
          </div>
        </Card>
      </section>
    </>
  );
}

type Tab = "models" | "work" | "help";
const TABS: [Tab, string][] = [
  ["models", "PCs and models"],
  ["work", "Who does what"],
  ["help", "Help another PC"],
];

export default function Pcs({ state }: { state: State }) {
  const part = usePlace().parts[1];
  const { data: v, error, reload } = usePcs();
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState(false);
  const tab: Tab = part === "work" || part === "help" ? part : "models";
  const helper = v?.helpers.find((h) => h.id === part);
  const on = v?.helpers.filter((h) => h.state === "on").map((h) => there(h));
  const look = async () => Promise.all([HERE, ...(on ?? [])].map((at) => post(`${at.base}/look`)));
  // How much memory is free changes all the time, and nobody tells it. So it is read when somebody looks.
  const looked = useRef(false);
  useEffect(() => {
    if (!v || looked.current) return;
    looked.current = true;
    look().catch(() => {});
  });
  if (!v) return <main className="flex-1">{error ? <Trouble error={error} retry={reload} /> : <Loading />}</main>;
  const at = helper ? there(helper) : HERE;
  const add = () => setAdding(true);
  return (
    <Page
      title="My PCs"
      about="Models that run on your own computers. They cost nothing, what you write stays with you, and they go on when the free allowances elsewhere are used up."
      actions={
        tab === "models" && (
          <Button
            icon={RefreshCw}
            busy={busy}
            tip="After you put files into the folder or closed other programs"
            onClick={async () => {
              setBusy(true);
              await attempt(look);
              setBusy(false);
            }}
          >
            Look again
          </Button>
        )
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      <Tabs value={tab} options={TABS} onPick={(t) => go(t === "models" ? "/pcs" : `/pcs/${t}`)} />
      {tab === "models" && (
        <>
          <Row v={v} id={at.id} onAdd={add} />
          <OnPc key={at.base} value={at}>
            {helper ? <Other h={helper} brand={state.brand.name} onAdd={add} /> : <Models brand={state.brand.name} local={state.settings.local} />}
          </OnPc>
        </>
      )}
      {tab === "work" && <Work v={v} state={state} onAdd={add} />}
      {tab === "help" && <Help v={v} state={state} />}
      {adding && <AddPc brand={state.brand} onClose={() => setAdding(false)} />}
    </Page>
  );
}
