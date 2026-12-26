// A service of the user's own, by its address: a program on this computer, another computer in the network, or somebody on
// the internet. The form asks only for what nobody else can know. The engine finds out the rest.

import { useState } from "react";
import { type Problem, atKey, post } from "../lib/api";
import { useData } from "../lib/data";
import type { Account, RefreshReport, Service } from "../lib/types";
import { Button, Dialog, Field, Fold, Input, Loading, Select, Switch, TextArea, Trouble, cx, toast } from "../ui";

export interface Made {
  account: Account;
  report: RefreshReport | null;
}

const EMPTY: Service = { name: "", address: "", format: null, money: "unknown", context: null, tools: null, images: false, models: [] };
const MONEY: [Service["money"], string, string][] = [
  ["own_computer", "It runs on my own computer", "On this one or on another in my network. Always allowed, also in strict free mode."],
  ["free", "It is free", "The app takes your word for it."],
  ["unknown", "It costs money, or I do not know", "Its models are listed, and strict free mode never uses them. Choose this too if a program on your computer passes questions on to a paid service."],
];

interface Props {
  /** Null: a new one. */
  id: string | null;
  hasKey: boolean;
  onClose: () => void;
  onMade: (made: Made) => void;
  onProfile: () => void;
}
export function ServiceForm(p: Props) {
  const { data, error } = useData<Service>(p.id && `/services/${p.id}`, "providers");
  if (!p.id) return <Form {...p} start={EMPTY} />;
  if (data) return <Form {...p} start={data} />;
  return (
    <Dialog title="Change it" onClose={p.onClose}>
      {error ? <Trouble error={error} /> : <Loading />}
    </Dialog>
  );
}

function Form({ id, hasKey, start, onClose, onMade, onProfile }: Props & { start: Service }) {
  const [s, setAll] = useState(start);
  const set = (what: Partial<Service>) => setAll((now) => ({ ...now, ...what }));
  // For a new one nothing is chosen, because only the user can know it.
  const [money, setMoney] = useState<Service["money"] | "">(id ? start.money : "");
  const [models, setModels] = useState(start.models.join("\n"));
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const noList = error?.kind === "no_list";
  const ready = !!s.address.trim() && money !== "";
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const names = models.split("\n").map((m) => m.trim()).filter(Boolean);
      const made = await post<Made>("/services", { ...s, id: id ?? undefined, key: key.trim() || undefined, money, models: names });
      if (id) toast("Saved.");
      else onMade(made);
      onClose();
    } catch (e) {
      setError(atKey(e));
      setBusy(false);
    }
  };
  const send = (e: React.KeyboardEvent) => e.key === "Enter" && ready && !busy && void save();
  return (
    <Dialog
      title={id ? `Change ${start.name}` : "Add your own"}
      width="38rem"
      onClose={onClose}
      footer={
        <>
          {!id && (
            <Button kind="quiet" className="mr-auto" tip="For everything this form does not ask, such as limits" onClick={onProfile}>
              Write a profile
            </Button>
          )}
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!ready} onClick={save}>
            {id ? "Save" : "Add"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Address" note="Everything that speaks OpenAI's or Anthropic's format works, for example http://127.0.0.1:11434 for Ollama on this computer.">
          {(field) => <Input id={field} value={s.address} placeholder="https://…" onChange={(e) => set({ address: e.target.value })} onKeyDown={send} className="font-mono text-[0.85rem]" />}
        </Field>
        <Field label="Your name for it">{(field) => <Input id={field} value={s.name} maxLength={60} placeholder="My service" onChange={(e) => set({ name: e.target.value })} onKeyDown={send} />}</Field>
        <Field label="Key" note={hasKey ? "Leave it empty to keep the present one." : "Only if the service wants one. It goes into your system's own safe for passwords, and only to this address."}>
          {(field) => <Input id={field} type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} onKeyDown={send} />}
        </Field>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1.5 text-[0.8125rem] font-medium">What does it cost?</legend>
          {MONEY.map(([kind, name, note]) => (
            <label key={kind} className={cx("flex items-start gap-3 rounded-xl border p-3 transition-colors", money === kind ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
              <input type="radio" name="money" className="mt-1 accent-accent" checked={money === kind} onChange={() => setMoney(kind)} />
              <span className="min-w-0 flex-1">
                <span className="text-sm font-medium">{name}</span>
                <span className="block text-[0.8125rem] text-soft">{note}</span>
              </span>
            </label>
          ))}
        </fieldset>
        {error && <Trouble error={error} />}
        <Fold key={noList ? "names" : "more"} title="More" note="format, abilities, names of the models" open={noList || start.models.length > 0}>
          <div className="flex flex-col gap-4 pt-1">
            <Field label="Names of its models" note="Only for a service that has no list of them. One on each line.">
              {(field) => <TextArea id={field} rows={2} value={models} onChange={(e) => setModels(e.target.value)} className="font-mono text-[0.85rem]" />}
            </Field>
            <Field label="Format">
              {(field) => (
                <Select<"" | "openai_chat" | "anthropic_messages">
                  id={field}
                  value={(s.format as "openai_chat" | null) ?? ""}
                  options={[["", "Find it out"], ["openai_chat", "OpenAI's (Chat Completions)"], ["anthropic_messages", "Anthropic's (Messages)"]]}
                  onPick={(format) => set({ format: format || null })}
                />
              )}
            </Field>
            <Field label="Longest conversation, in tokens" note="Where the service does not say it itself. Empty: 32,768.">
              {(field) => <Input id={field} type="number" min={512} placeholder="32768" value={s.context ?? ""} onChange={(e) => set({ context: Math.round(Number(e.target.value)) || null })} className="w-36" />}
            </Field>
            <Switch on={s.tools !== false} onChange={(tools) => set({ tools })} label="Its models can use tools" note="Files, commands and web pages. Where the service says something else about a model, that counts." />
            <Switch on={s.images} onChange={(images) => set({ images })} label="Its models can see pictures" />
          </div>
        </Fold>
      </div>
    </Dialog>
  );
}
