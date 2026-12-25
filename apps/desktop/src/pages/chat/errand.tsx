// A question on its way to a chat website. The app writes the text. The user takes it there and brings the answer back.

import { ClipboardPaste, Download, ExternalLink } from "lucide-react";
import { type MouseEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Problem, asProblem, far, post, save } from "../../lib/api";
import { goesAlong } from "../../lib/by-hand";
import { brief, when } from "../../lib/format";
import { byTouch } from "../../lib/screen";
import type { Errand, WebChat, Website } from "../../lib/types";
import { Button, CopyButton, Dialog, Field, Fold, Input, Link, Notice, Switch, TextArea, Trouble, attempt, toast } from "../../ui";

const Step = ({ n, children }: { n: number; children: ReactNode }) => (
  <li className="flex gap-3">
    <span aria-hidden className="mt-px grid size-5 shrink-0 place-items-center rounded-full bg-tint text-[0.75rem] font-semibold text-accent">
      {n}
    </span>
    <div className="flex min-w-0 flex-1 flex-col gap-2">{children}</div>
  </li>
);

const bare = (address: string) => address.replace(/^https:\/\//, "").replace(/\/$/, "");

/** Copies the text and opens the website in the user's own browser. The app itself sends nothing there. */
function Take({ e, site, onTaken }: { e: Errand; site: Website; onTaken: () => void }) {
  const to = e.goes_on?.address || site.address;
  const take = async (event: MouseEvent) => {
    // On another device the link opens by itself. On this PC the engine asks Windows to do it, once the text is copied.
    if (!far) event.preventDefault();
    try {
      await navigator.clipboard.writeText(e.text);
    } catch {
      return toast("Copying is not allowed here.", "bad", "Mark the text above and copy it yourself.");
    }
    onTaken();
    if (!far) post("/system/open", { what: "url", url: to }).catch(() => open(to, "_blank", "noreferrer,noopener"));
  };
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
      <a
        href={to}
        target="_blank"
        rel="noreferrer noopener"
        onClick={take}
        className="inline-flex h-9 shrink-0 items-center gap-2 rounded-lg bg-accent px-3.5 text-sm font-medium whitespace-nowrap text-on no-underline hover:brightness-110"
      >
        <ExternalLink size={16} aria-hidden />
        Copy and open {site.name}
      </a>
      <CopyButton small={false} text={e.text} label="Only copy the text" />
      <span className="min-w-0 truncate text-[0.8125rem] text-faint">{bare(to)}</span>
    </div>
  );
}

/** Where the answer is pasted. */
function Bring({ e, site, waits }: { e: Errand; site: Website; waits: boolean }) {
  const [text, setText] = useState("");
  const [partial, setPartial] = useState(false);
  const [model, setModel] = useState("");
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    // Whoever comes back from the website only has to press Ctrl+V.
    if (!waits || byTouch()) return;
    const back = () => field.current?.focus({ preventScroll: true });
    addEventListener("focus", back);
    return () => removeEventListener("focus", back);
  }, [waits]);
  const bring = async () => {
    setBusy(true);
    setError(null);
    try {
      await post(`/errands/${e.id}/answer`, { text, partial, model, address });
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <>
      <TextArea
        ref={field}
        rows={2}
        most={260}
        aria-label={`Answer from ${site.name}`}
        placeholder={`Paste the answer from ${site.name}`}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setError(null);
        }}
        onKeyDown={(e) => e.key === "Enter" && (e.ctrlKey || e.metaKey) && text.trim() && !busy && void bring()}
      />
      {error && <Trouble error={error} />}
      <Fold title="More about this answer" note="optional">
        <div className="flex flex-col gap-3 pt-1">
          <Switch on={partial} onChange={setPartial} label="It broke off there" note="You can then go on with it." />
          <Field label="Address of the chat" note="Next time the app opens this chat. Copy it from your browser.">
            {(id) => <Input id={id} value={address} placeholder={e.goes_on?.address || `${site.address}…`} onChange={(e) => setAddress(e.target.value)} />}
          </Field>
          <Field label="Model" note="Stands below the answer, so that you know later who wrote it.">
            {(id) => <Input id={id} value={model} onChange={(e) => setModel(e.target.value)} />}
          </Field>
        </div>
      </Fold>
      <Button kind="main" className="self-start" busy={busy} disabled={!text.trim()} onClick={bring}>
        Use this answer
      </Button>
    </>
  );
}

export function ErrandCard({ e, inChat }: { e: Errand; inChat?: boolean }) {
  const [taken, setTaken] = useState(false);
  const { site, about } = e;
  const act = (path: string, body?: object) => attempt(() => post(path, body));
  const stop = (
    <Button small kind="quiet" onClick={() => act(`/runs/${e.run_id}/cancel`)}>
      Stop
    </Button>
  );
  if (!site)
    return (
      <Notice tone="warn" action={stop}>
        The website of this question is no longer on the list of the app. Ask again with another one.
      </Notice>
    );
  const files = about.attach;
  return (
    <section aria-label={`Take this to ${site.name}`} className="rounded-2xl border border-strong bg-panel shadow-card">
      <header className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 border-b border-line px-4 py-2.5">
        <ClipboardPaste size={17} aria-hidden className="shrink-0 text-accent" />
        <h3 className="text-[0.9375rem]">Take this to {site.name}</h3>
        <span className="flex min-w-0 flex-1 basis-32">
          {!inChat && (
            <Link to={`/chat/${e.conversation_id}`} className="truncate text-[0.8125rem] touch:py-2">
              {e.title}
            </Link>
          )}
        </span>
        <span className="text-[0.8rem] text-faint">Waits until {when(e.expires_at)}</span>
      </header>
      <ol className="flex flex-col gap-4 px-4 py-3.5 text-sm">
        <Step n={1}>
          <p>
            {e.goes_on ? (
              <>Go on in your chat there from {when(e.goes_on.created_at)}.</>
            ) : (
              <>
                Begin a new chat there. {about.why && <span className="text-soft">{about.why}</span>}
              </>
            )}
          </p>
          <pre tabIndex={0} aria-label="The text to take there" className="max-h-40 resize-y overflow-y-auto rounded-lg bg-sunken px-3 py-2 font-sans text-[0.8125rem] wrap-anywhere whitespace-pre-wrap">
            {e.text}
          </pre>
          <p className="text-[0.8125rem] text-faint">
            {goesAlong(e)} About {brief(e.tokens)} tokens.
          </p>
          <Take e={e} site={site} onTaken={() => setTaken(true)} />
        </Step>
        <Step n={2}>
          <p>
            Paste it there{files.length > 0 && `, attach ${files.length === 1 ? "this file" : "these files"}`} and send it. Copy the answer when it is complete.
          </p>
          {files.length > 0 && (
            <div className="flex flex-wrap gap-2">
              {files.map((f) => (
                <Button key={f.id} small icon={Download} className="max-w-full" onClick={() => attempt(() => save(`/files/${f.id}`, f.name))}>
                  <span className="min-w-0 truncate">{f.name}</span>
                </Button>
              ))}
            </div>
          )}
        </Step>
        <Step n={3}>
          <Bring e={e} site={site} waits={taken} />
        </Step>
      </ol>
      <footer className="flex flex-wrap items-center gap-x-1 gap-y-2 border-t border-line px-4 py-2.5">
        <p className="min-w-0 flex-1 basis-72 text-[0.8rem] text-faint">
          The app sends nothing there. {site.maker} reads what you paste. {site.training}
        </p>
        {e.goes_on && (
          <Button small kind="quiet" tip="With everything that matters from here. It does not lift a limit that you have reached there." onClick={() => act(`/errands/${e.id}/fresh`)}>
            New chat there
          </Button>
        )}
        <Button small kind="quiet" tip="The app picks one that is free. Nothing goes to the website." onClick={() => act(`/runs/${e.run_id}/model`, { route_id: null })}>
          Let a model answer
        </Button>
        {stop}
      </footer>
    </section>
  );
}

/** A thin line where a conversation went on in a new chat on a website. */
export const NewChat = ({ chat, name }: { chat: WebChat; name: string }) => (
  <p className="flex items-center gap-3 text-[0.8rem] text-faint">
    <span aria-hidden className="h-px min-w-4 flex-1 bg-line" />
    <span className="max-w-[80%] text-center">
      A new chat at {name} begins here. {chat.why}
    </span>
    <span aria-hidden className="h-px min-w-4 flex-1 bg-line" />
  </p>
);

/** Something was written into the usual box while an answer from a website is still missing. It may be that answer. */
export function WhichOne({ e, onAnswer, onQuestion, onClose }: { e: Errand; onAnswer: () => void; onQuestion: () => void; onClose: () => void }) {
  const name = e.site?.name ?? "the website";
  return (
    <Dialog
      title={`Is this the answer from ${name}?`}
      width="29rem"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onQuestion}>It is a new question</Button>
          <Button kind="main" data-first="" onClick={onAnswer}>
            It is the answer
          </Button>
        </>
      }
    >
      <p className="text-sm text-soft">Your last question still waits for its answer from {name}. A new question takes its place.</p>
    </Dialog>
  );
}
