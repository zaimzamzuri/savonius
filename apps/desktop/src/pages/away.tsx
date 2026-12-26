// The app when its user is somewhere else: a bot at Telegram or Discord, or the whole app on the user's other devices.

import { ExternalLink, KeyRound, Laptop, MessagesSquare, Plus, RefreshCw, Send, Smartphone, Trash2, Unplug } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Problem, asProblem, post, put, remove } from "../lib/api";
import { useData } from "../lib/data";
import { moment, plural, time } from "../lib/format";
import { Outside } from "../lib/markdown";
import { MODES, change, useProjects } from "../lib/state";
import type { AwayView, BotView, Code, Device, Dots, Mode, State, Way } from "../lib/types";
import { Badge, Button, Card, CopyButton, Dot, Field, Fold, IconButton, Input, Link, Loading, Notice, Page, Select, Switch, Trouble, ask, attempt } from "../ui";

const Go = ({ href, children }: { href: string; children: ReactNode }) => (
  <Outside href={href} className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-lg border border-strong bg-panel px-2.5 text-[0.8125rem] whitespace-nowrap text-text no-underline hover:bg-sunken">
    <ExternalLink size={14} aria-hidden />
    {children}
  </Outside>
);

/** Black on white in both themes, because not every camera reads it the other way round. */
const Picture = ({ dots, label }: { dots: Dots; label: string }) => (
  <svg viewBox={`0 0 ${dots.size} ${dots.size}`} role="img" aria-label={label} shapeRendering="crispEdges" className="size-40 shrink-0 rounded-lg bg-white">
    <path d={dots.path} fill="#000" />
  </svg>
);

/** A code as a picture and as text, for as long as it holds. */
export function CodeBox({ code, picture, children, renew, busy }: { code: Code; picture: string; children: ReactNode; renew: () => void; busy?: boolean }) {
  if (code.lost)
    return (
      <Notice
        tone="warn"
        action={
          <Button small busy={busy} onClick={renew}>
            Make a new one
          </Button>
        }
      >
        This code was tried too often, so it does not work any more.
      </Notice>
    );
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
      {code.picture && <Picture dots={code.picture} label={picture} />}
      <div className="flex min-w-52 flex-1 flex-col items-start gap-2 text-sm">
        {children}
        <span className="flex items-center gap-1.5">
          <code className="text-base font-semibold tracking-wider select-all">{code.text}</code>
          <CopyButton text={code.text} label="Copy the code" />
        </span>
        <span className="text-[0.8125rem] text-faint">Holds until {time(code.until)} and works once.</span>
      </div>
    </div>
  );
}

// Bots --------------------------------------------------------------------------------------------

type Service = keyof AwayView["bots"];
const NAMES: Record<Service, string> = { telegram: "Telegram", discord: "Discord" };
const DEVELOPERS = "https://discord.com/developers/applications";
const STEPS: Record<Service, ReactNode[]> = {
  telegram: [
    <>
      Open <Outside href="https://t.me/BotFather">BotFather</Outside> in Telegram and send it <code>/newbot</code>.
    </>,
    <>Give the bot a name. BotFather then answers with a token.</>,
    <>Copy the token and paste it here.</>,
  ],
  discord: [
    <>
      Make a new application on <Outside href={DEVELOPERS}>Discord's page for developers</Outside>.
    </>,
    <>On its page Bot, make a token and copy it. Switch off Public Bot there, so that nobody else can add it.</>,
    <>Paste the token here.</>,
  ],
};

function Connect({ service }: { service: Service }) {
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      await put(`/away/bots/${service}`, { token: token.trim() });
      setToken("");
      // Nobody else can use it before that, so there is no reason to wait for a click.
      if (service === "telegram") await post("/away/telegram/code");
    } catch (e) {
      setError(asProblem(e));
    }
    setBusy(false);
  };
  return (
    <>
      <ol className="flex list-decimal flex-col gap-1 pl-5 text-sm marker:text-faint">
        {STEPS[service].map((step, i) => (
          <li key={i}>{step}</li>
        ))}
      </ol>
      <Field label="Token of your bot" note="It goes into your system's own safe for passwords. Whoever has it can write as your bot, so do not show it to anybody.">
        {(id) => (
          <div className="flex gap-2">
            <Input id={id} type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} onKeyDown={(e) => e.key === "Enter" && token.trim() && !busy && void connect()} />
            <Button icon={KeyRound} busy={busy} disabled={!token.trim()} onClick={connect}>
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
export function Connected({ service, bot }: { service: Service; bot: BotView }) {
  const [busy, setBusy] = useState(false);
  const name = NAMES[service];
  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    await attempt(work);
    setBusy(false);
  };
  const renew = () => run(() => post("/away/telegram/code"));
  const forget = async () => {
    const yes = await ask({
      title: `Disconnect the bot at ${name}?`,
      text: "Its token is deleted from this computer. The chats stay in the app. The bot itself stays at " + name + " until you delete it there.",
      yes: "Disconnect",
      bad: true,
    });
    if (yes !== null) await attempt(() => remove(`/away/bots/${service}`), "Disconnected.");
  };
  const waits = !bot.trouble && (service === "telegram" ? !bot.owner : !bot.reached);
  return (
    <>
      <div className="flex items-start gap-2">
        <span className="flex h-5 items-center">
          <Dot tone={bot.trouble ? "bad" : waits || !bot.open ? "warn" : "good"} label={bot.trouble ? "It does not work" : waits ? "It waits for you" : bot.open ? "It works" : "Connecting"} />
        </span>
        <div className="min-w-0 flex-1 text-sm wrap-anywhere">
          <span className="font-medium">{bot.name}</span> {bot.handle && <span className="text-soft">@{bot.handle}</span>}
          <div className="text-[0.8125rem] text-faint">
            {bot.owner && !waits ? `Only ${bot.owner} gets an answer. ` : ""}
            {bot.chats > 0 ? `${plural(bot.chats, "chat")} so far.` : !waits && "No chat yet. Write to it, and it answers."}
          </div>
        </div>
        <IconButton small icon={Unplug} label="Disconnect" onClick={forget} />
      </div>
      {bot.trouble && <Notice tone="bad">{bot.trouble}</Notice>}
      {service === "telegram" && bot.code ? (
        <CodeBox code={bot.code} picture={`Opens your bot in ${name}`} renew={renew} busy={busy}>
          <span>
            {bot.owner ? "Whoever sends this code to the bot takes it over." : "Now the bot has to know who you are."} Read the picture with your phone, or press the button, and then Start in Telegram.
          </span>
          {bot.code.link && <Go href={bot.code.link}>Open Telegram</Go>}
        </CodeBox>
      ) : (
        service === "telegram" &&
        !bot.trouble && (
          <div>
            <Button small busy={busy} icon={bot.owner ? undefined : KeyRound} kind={bot.owner ? "quiet" : "main"} className={bot.owner ? "-ml-2.5" : ""} onClick={renew}>
              {bot.owner ? "Use another account" : "Tell the bot who you are"}
            </Button>
          </div>
        )
      )}
      {service === "telegram" && bot.owner && !bot.code && !bot.topics && <p className="text-[0.8125rem] text-faint">Tip: when you switch on topics for this bot in BotFather, every chat gets a topic of its own.</p>}
      {service === "discord" && waits && (
        <Notice
          action={
            <span className="flex flex-wrap justify-end gap-1.5">
              <Go href={bot.link}>Add it</Go>
              <Button small busy={busy} onClick={() => run(() => post("/away/discord/hello"))}>
                Try again
              </Button>
            </span>
          }
        >
          At Discord a bot can only write to people who share a server with it. Add it to a server of yours, even an empty one, then try again.
        </Notice>
      )}
      {service === "discord" && bot.public && (
        <Notice>
          Others could add your bot to their servers. They get no answer from it, but it is better to switch off Public Bot on <Outside href={DEVELOPERS}>Discord's page for developers</Outside>.
        </Notice>
      )}
    </>
  );
}

function Bot({ service, icon: Glyph, about, bot }: { service: Service; icon: typeof Send; about: string; bot: BotView | null }) {
  return (
    <Card className="flex min-w-0 flex-col gap-3 p-4">
      <div className="flex items-start gap-3">
        <Glyph size={18} strokeWidth={1.7} aria-hidden className="mt-0.5 shrink-0 text-accent" />
        <div>
          <h2 className="text-base">{NAMES[service]}</h2>
          <p className="text-[0.8125rem] text-faint">{about}</p>
        </div>
      </div>
      {bot ? <Connected service={service} bot={bot} /> : <Connect service={service} />}
    </Card>
  );
}

/** What chats that come through a messenger may do. */
function Rules({ state }: { state: State }) {
  const { data: projects } = useProjects();
  const { away } = state.settings;
  const save = (what: Partial<typeof away>) => attempt(() => change({ away: what }));
  const open = (projects ?? []).filter((p) => !p.archived);
  return (
    <section aria-label="Chats through a bot" className="flex flex-col gap-3">
      <div>
        <h2 className="text-base">Chats through a bot</h2>
        <p className="mt-0.5 max-w-2xl text-[0.8125rem] text-faint">Telegram and Discord can read what goes through them. What needs your yes is asked there too. Only deleting and other risky things need it in the app itself, and administrator rights are never given from there.</p>
      </div>
      <Card>
        <div className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-line px-4 py-3">
          <div className="min-w-56 flex-1 text-sm">Mode of a new chat</div>
          <Select<Mode | ""> aria-label="Mode of a new chat" className="w-auto!" value={away.mode ?? ""} options={[["", "The same as in the app"], ...MODES.map((m) => [m.id, m.name] as [Mode, string])]} onPick={(m) => save({ mode: m || null })} />
        </div>
        <div className="border-b border-line px-4 py-3">
          <Switch label="Say which model has answered" on={away.show_model} onChange={(on) => save({ show_model: on })} />
        </div>
        <div className="flex flex-col gap-2.5 px-4 py-3">
          <div>
            <div className="text-sm">Projects a bot may work in</div>
            <div className="text-[0.8125rem] text-faint">{open.length ? "Parts of their files can then pass through the messenger." : "There is no project yet. Without one, a bot can talk and search the web."}</div>
          </div>
          {open.map((p) => (
            <Switch
              key={p.id}
              label={p.name}
              note={p.sensitivity === "normal" ? undefined : "Its files are marked as not for others, so it stays in the app."}
              disabled={p.sensitivity !== "normal"}
              on={p.sensitivity === "normal" && away.projects.includes(p.id)}
              onChange={(on) => save({ projects: on ? [...away.projects, p.id] : away.projects.filter((id) => id !== p.id) })}
            />
          ))}
        </div>
      </Card>
    </section>
  );
}

// Other devices ------------------------------------------------------------------------------------

const TAILSCALE = "https://tailscale.com/download";
/** What is missing for the way, and what helps. Exported for the tests. */
export function WayNow({ way }: { way: Way }) {
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    await attempt(() => post("/away/look"));
    setBusy(false);
  };
  const again = (
    <Button small icon={RefreshCw} busy={busy} onClick={look}>
      Look again
    </Button>
  );
  const missing = (text: ReactNode, href?: string, open?: string) => (
    <Notice
      tone="warn"
      action={
        <span className="flex flex-wrap justify-end gap-1.5">
          {href && <Go href={href}>{open}</Go>}
          {again}
        </span>
      }
    >
      {text}
    </Notice>
  );
  switch (way.state) {
    case "off":
      return null;
    case "missing":
      return missing("Tailscale is not on this computer yet. Install it here and on your other device, and sign in to the same account on both.", TAILSCALE, "Get Tailscale");
    case "signed_out":
      return missing("Tailscale is on this computer, but nobody is signed in. Click its icon beside the clock and sign in.");
    case "stopped":
      return missing("Tailscale is switched off. Click its icon beside the clock and choose Connect.");
    case "no_names":
      return missing("Your Tailscale network gives its devices no names. Switch on MagicDNS there.", "https://login.tailscale.com/admin/dns", "Open the page");
    case "no_https":
      return missing("Your Tailscale network has no certificates yet. Allow them once on this page. The app goes on by itself after that.", way.link, "Open the page");
    case "trouble":
      return missing(way.why);
    case "starting":
      return (
        <div role="status" className="flex items-center gap-2 text-sm text-soft">
          <Dot tone="warn" pulse />
          The way is being opened.
        </div>
      );
    case "open":
      return (
        <>
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
            <Badge tone="good">Open</Badge>
            <code className="break-all select-all">{way.address}</code>
            <CopyButton text={way.address} label="Copy the address" />
          </div>
          {way.problem && (
            <Notice tone="warn" action={again}>
              This computer could not open the address itself: {way.problem}. The first certificate can take a minute. If your device cannot open it either, look at Tailscale on this computer.
            </Notice>
          )}
        </>
      );
  }
}

/** Exported for the tests. */
export function DeviceRow({ d }: { d: Device }) {
  const forget = async () => {
    const yes = await ask({
      title: d.this ? "Sign out here?" : `Shut out ${d.name}?`,
      text: d.this ? "To come in again, this device needs a new code from your computer." : "It is cut off at once. To come in again it needs a new code.",
      yes: d.this ? "Sign out" : "Shut out",
      bad: true,
    });
    if (yes !== null) await attempt(() => remove(`/away/devices/${d.id}`));
  };
  return (
    <li className="flex items-center gap-3 border-t border-line py-2.5">
      {/Mac|PC|Chromebook/.test(d.name) ? <Laptop size={17} aria-hidden className="shrink-0 text-faint" /> : <Smartphone size={17} aria-hidden className="shrink-0 text-faint" />}
      <div className="min-w-0 flex-1 text-sm">
        <span className="wrap-anywhere">{d.name}</span> {d.this && <Badge tone="accent">This device</Badge>}
        <div className="text-[0.8125rem] text-faint">{d.seen_at ? `Last here: ${moment(d.seen_at)}` : "Never here"}</div>
      </div>
      <IconButton small icon={Trash2} label={d.this ? "Sign out" : `Shut out ${d.name}`} onClick={forget} />
    </li>
  );
}

function Devices({ state, v }: { state: State; v: AwayView }) {
  const { away } = state.settings;
  const [busy, setBusy] = useState(false);
  const [port, setPort] = useState(String(away.port));
  useEffect(() => setPort(String(away.port)), [away.port]);
  const turn = async (on: boolean) => {
    if (on) {
      const yes = await ask({
        title: "Open the app for your other devices?",
        text: (
          <div className="flex flex-col gap-2">
            <p>Whoever is signed in there can do what you can do here: read your files and run commands on this computer. Only devices in your own Tailscale network can reach it, and each one needs a code from here first.</p>
            <p>The address gets a real certificate. Those are listed in public, so the name of this computer in your Tailscale network can be read there. Nothing else.</p>
          </div>
        ),
        yes: "Open it",
      });
      if (yes === null) return;
    }
    await attempt(() => change({ away: { remote: on } }));
  };
  const invite = async () => {
    setBusy(true);
    await attempt(() => post("/away/devices/code"));
    setBusy(false);
  };
  const move = async () => {
    const n = Number(port);
    if (n === away.port) return;
    if (!Number.isInteger(n) || (await attempt(() => change({ away: { port: n } }).then(() => true))) !== true) setPort(String(away.port));
  };
  return (
    <section aria-label="The whole app on your other devices" className="flex flex-col gap-3">
      <div>
        <h2 className="text-base">The whole app on your other devices</h2>
        <p className="mt-0.5 max-w-2xl text-[0.8125rem] text-faint">
          Everything you see here, in the browser of your phone or another computer, wherever you are. <Outside href="https://tailscale.com">Tailscale</Outside> connects your devices with each other, encrypted and with nothing open to the internet. It is free for personal use.
        </p>
      </div>
      <Card className="flex flex-col gap-3 p-4">
        <Switch label="Open the app for my other devices" note={state.far ? "You are using it right now, so it can only be switched off at the computer itself." : "Every device signs in once, with a code from this computer."} disabled={state.far} on={away.remote} onChange={turn} />
        <WayNow way={v.way} />
        {v.way.state === "open" && !state.far && (v.code ? (
          <CodeBox code={v.code} picture="Opens the app on your phone" renew={invite} busy={busy}>
            <span>Read this with the camera of your phone. On another computer, open the address above and type the code.</span>
          </CodeBox>
        ) : (
          <div>
            <Button kind="main" icon={Plus} busy={busy} onClick={invite}>
              Let a device in
            </Button>
          </div>
        ))}
        {v.devices.length > 0 && (
          <ul aria-label="Your devices">
            {v.devices.map((d) => (
              <DeviceRow key={d.id} d={d} />
            ))}
          </ul>
        )}
        {!state.far && (
          <Fold title="More">
            <Field label="Port of the address" note="Only if another service of yours uses this one. Your devices stay signed in.">
              {(id) => <Input id={id} inputMode="numeric" className="w-28!" value={port} onChange={(e) => setPort(e.target.value)} onBlur={move} onKeyDown={(e) => e.key === "Enter" && void move()} />}
            </Field>
          </Fold>
        )}
      </Card>
    </section>
  );
}

/** Whether all this goes on without a window, which it has to when nobody sits here. */
function Stays({ state }: { state: State }) {
  if (!state.desktop || !state.reached || state.settings.desktop.stay) return null;
  return (
    <Notice
      action={
        <Button small onClick={() => attempt(() => change({ desktop: { stay: true } }), "It goes on beside the clock now.")}>
          Keep it going
        </Button>
      }
    >
      When you close this window, the app ends and nobody answers any more. It can go on in the background instead. <Link to="/settings/general">It can also start when you sign in.</Link>
    </Notice>
  );
}

export default function Away({ state }: { state: State }) {
  // Chats count too: one that begins at a bot, and one that is deleted here.
  const { data: v, error, reload } = useData<AwayView>("/away", "bots", "devices", "settings", "conversations");
  const ends = Math.min(...[v?.code, v?.bots.telegram?.code].map((c) => c?.until ?? Infinity));
  useEffect(() => {
    if (ends === Infinity) return;
    const t = setTimeout(reload, Math.max(500, ends - Date.now() + 500));
    return () => clearTimeout(t);
  }, [ends, reload]);
  if (!v) return <main className="flex-1">{error ? <Trouble error={error} retry={reload} /> : <Loading />}</main>;
  return (
    <Page title="On the go" about="Use the app when you are somewhere else. This computer has to be on and awake, with the app open.">
      {error && <Trouble error={error} retry={reload} />}
      <Stays state={state} />
      <div className="grid items-start gap-3 lg:grid-cols-2">
        <Bot service="telegram" icon={Send} about="Write to a bot of your own. That starts a chat here, and the answer comes back to your phone." bot={v.bots.telegram} />
        <Bot service="discord" icon={MessagesSquare} about="The same, in direct messages with a bot of your own." bot={v.bots.discord} />
      </div>
      {(v.bots.telegram || v.bots.discord) && <Rules state={state} />}
      <Devices state={state} v={v} />
      {state.desktop && (v.bots.telegram || v.bots.discord || state.settings.away.remote) && (
        <Card className="p-4">
          <Switch
            label="Keep this computer awake"
            note="A computer that nobody touches falls asleep, and then nothing from outside reaches the app. The screen may still go dark."
            on={state.settings.away.awake}
            onChange={(awake) => attempt(() => change({ away: { awake } }))}
          />
        </Card>
      )}
    </Page>
  );
}
