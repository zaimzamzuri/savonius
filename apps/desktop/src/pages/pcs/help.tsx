// This PC as one that runs models for another PC of the user.

import { KeyRound, ShieldCheck, Unlink } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { post, remove } from "../../lib/api";
import { moment } from "../../lib/format";
import { change } from "../../lib/state";
import type { PcsView, State } from "../../lib/types";
import { Button, Card, CopyButton, Dot, Field, Fold, Input, Link, Notice, Switch, ask, attempt } from "../../ui";
import { CodeBox } from "../away";

/** The port that needs no mention, because the other PC tries it by itself. */
const USUAL = 47_643;

/** Saves when somebody leaves the field or presses Enter, and takes back what the engine does not want. */
function Kept({ id, value, onSave, ...rest }: { id: string; value: string; onSave: (v: string) => Promise<void>; placeholder?: string; className?: string; inputMode?: "numeric" }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const save = async () => {
    if (text.trim() !== value && (await attempt(() => onSave(text.trim()).then(() => true))) !== true) setText(value);
  };
  return <Input id={id} value={text} onChange={(e) => setText(e.target.value)} onBlur={save} onKeyDown={(e) => e.key === "Enter" && void save()} {...rest} />;
}

/** Who is helped, and how it stands with them. Exported for the tests. */
export function Main({ main }: { main: NonNullable<PcsView["helping"]["main"]> }) {
  const forget = async () => {
    const yes = await ask({ title: `Stop helping ${main.name}?`, text: "It cannot use the models here any more, until you give it a new code.", yes: "Stop helping", bad: true });
    if (yes !== null) await attempt(() => remove("/pcs/main"));
  };
  return (
    <div className="flex items-start gap-2 text-sm">
      <span className="flex h-5 items-center">
        <Dot tone={main.there ? "good" : "plain"} label={main.there ? "It is there" : "It is away"} />
      </span>
      <div className="min-w-0 flex-1">
        <span className="font-medium wrap-anywhere">{main.name}</span> uses the models of this computer.
        <div className="text-[0.8125rem] text-faint">{main.there ? "It is connected now." : main.seen_at ? `It was last here ${moment(main.seen_at)}.` : "It was never here."}</div>
      </div>
      <Button small kind="quiet" icon={Unlink} onClick={forget}>
        Stop helping it
      </Button>
    </div>
  );
}

export function Help({ v, state }: { v: PcsView; state: State }) {
  const { pcs, desktop } = state.settings;
  const { helping } = v;
  const { main, code } = helping;
  const [busy, setBusy] = useState(false);
  // A code that has run out is no longer shown.
  const [, again] = useState(0);
  useEffect(() => {
    if (!code) return;
    const t = setTimeout(() => again((n) => n + 1), Math.max(500, code.until - Date.now() + 500));
    return () => clearTimeout(t);
  }, [code]);
  const turn = async (on: boolean) => {
    if (on) {
      const yes = await ask({
        title: "Let this computer help another PC?",
        text: (
          <div className="flex flex-col gap-2">
            <p>Your main PC can then use the models here and look after them. It gets no files, no chats and no keys of this computer, and nothing that it asks is kept here.</p>
            <p>Your system may ask whether the app may be called from your network. Say yes, or your main PC cannot reach it.</p>
            {state.desktop && <p>The app starts when you sign in from now on, and goes on beside the clock when you close the window. While your main PC is connected, this one does not fall asleep. You can change all of that.</p>}
          </div>
        ),
        yes: "Let it help",
      });
      if (yes === null) return;
    }
    // Nobody sits in front of a helper to start the app or to keep its window open.
    const goes = on && state.desktop ? { desktop: { stay: true, autostart: true } } : {};
    await attempt(() => change({ pcs: { help: on }, ...goes }));
  };
  const invite = async () => {
    setBusy(true);
    await attempt(() => post("/pcs/code"));
    setBusy(false);
  };
  const firewall = async () => {
    setBusy(true);
    await attempt(() => post("/pcs/firewall"), "Windows lets your own network reach the app now.");
    setBusy(false);
  };
  const text = (children: ReactNode) => <p className="max-w-2xl text-sm text-soft">{children}</p>;
  if (state.far) return text("This is set at the computer itself.");
  const holds = code && (code.lost || code.until > Date.now()) ? code : null;
  const at = (ip: string) => (helping.port === USUAL ? ip : `${ip}:${helping.port}`);
  return (
    <>
      {text("If you work at another PC, this one can run models for it. Both then work at the same time, and only text goes from one to the other, encrypted and without a cloud in between.")}
      <Card className="flex flex-col gap-4 p-4">
        <Switch label="This computer helps another PC" note="It gives its models and nothing else." on={pcs.help} onChange={turn} />
        {pcs.help && helping.problem && <Notice tone={helping.port ? "warn" : "bad"}>{helping.problem}</Notice>}
        {pcs.help && main && <Main main={main} />}
        {pcs.help && helping.port && (
          <>
            {holds ? (
              <CodeBox code={{ ...holds, link: null, picture: null }} picture="" renew={invite} busy={busy}>
                <span>On your main PC, open My PCs, choose Add a PC, and type this code there.</span>
              </CodeBox>
            ) : (
              <div className="flex flex-wrap items-center gap-3 text-sm">
                <Button kind={main ? "plain" : "main"} small={!!main} icon={KeyRound} busy={busy} onClick={invite}>
                  {main ? "Pair it with another PC instead" : "Show a code"}
                </Button>
                {!main && <span className="text-soft">With it your main PC gets to know this one.</span>}
              </div>
            )}
            <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
              <Field label="What it is called on your main PC" note={`Empty: ${v.usual_name}, the name it has in your network.`}>
                {(id) => <Kept id={id} value={pcs.name} placeholder={v.usual_name} onSave={(name) => change({ pcs: { name } })} />}
              </Field>
              {!!helping.addresses?.length && (
                <div className="text-sm sm:row-span-2">
                  <div className="text-[0.8125rem] font-medium">Its address, if your main PC does not find it</div>
                  <ul className="mt-1 flex flex-col">
                    {helping.addresses.map((ip) => (
                      <li key={ip} className="flex items-center gap-1.5">
                        <code className="select-all">{at(ip)}</code>
                        <CopyButton text={at(ip)} label={`Copy ${at(ip)}`} />
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {state.desktop && <Switch label="Stay awake for it" note="While your main PC is connected, this one does not fall asleep." on={pcs.awake} onChange={(awake) => attempt(() => change({ pcs: { awake } }))} />}
            </div>
          </>
        )}
        {pcs.help && (
          <Fold title="If it cannot be reached" open={!helping.port}>
            <div className="flex flex-col items-start gap-4 pt-1 text-sm">
              {state.admin.here !== "none" && (
                <div className="flex flex-wrap items-center gap-3">
                  <p className="min-w-56 flex-1 text-soft">Windows' firewall may be in the way. The app can ask Windows to let your own network through to it, and nobody else. Windows then asks you.</p>
                  <Button small icon={ShieldCheck} busy={busy} onClick={firewall}>
                    Let my network through
                  </Button>
                </div>
              )}
              <Field label="Port" note="Only if another program uses this one.">
                {(id) => <Kept id={id} inputMode="numeric" className="w-28!" value={String(pcs.port)} onSave={(port) => change({ pcs: { port: port === "" ? null : Number(port) } })} />}
              </Field>
              {state.desktop && !(desktop.stay && desktop.autostart) && (
                <p className="text-soft">
                  A helper should start when you sign in and go on without its window. Both are under <Link to="/settings/general">Settings, General</Link>.
                </p>
              )}
            </div>
          </Fold>
        )}
      </Card>
    </>
  );
}
