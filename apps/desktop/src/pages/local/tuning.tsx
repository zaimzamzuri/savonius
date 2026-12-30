// Every setting a model runs with. An empty field means that llama.cpp decides, from what is free at that moment. MLX and
// OpenVINO have only a few of them, and Strata has fewer still.

import { useState } from "react";
import { type Problem, asProblem, patch } from "../../lib/api";
import { brief, size } from "../../lib/format";
import { useAt } from "../../lib/pcs";
import { TITLES } from "../../lib/local";
import type { Ahead, Extra, LocalModel, Runs, Tuning } from "../../lib/types";
import { Button, Dialog, Field, Fold, Input, Notice, Select, Switch, Trouble, toast } from "../../ui";

type Numbers = { [K in keyof Tuning]-?: Tuning[K] extends number | null ? K : never }[keyof Tuning];

/** `one`: the graphics part has no memory of its own. `choice`: Betelgeuse is there as well. */
export function TuningDialog({ m, one, idle, choice, onClose }: { m: LocalModel; one: boolean; idle: number; choice?: boolean; onClose: () => void }) {
  const at = useAt();
  const [t, setAll] = useState(m.tuning);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const set = (what: Partial<Tuning>) => setAll((now) => ({ ...now, ...what }));
  const save = async (tuning: Partial<Tuning>) => {
    setBusy(true);
    setError(null);
    try {
      await patch(`${at.base}/models`, { id: m.id, tuning });
      toast("Saved. It counts from the next question on.");
      onClose();
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  /** `per`: how many of what is shown make one of what is kept. */
  const amount = (key: Numbers, label: string, note: string, { unit, usual = "by itself", per = 1 }: { unit?: string; usual?: string; per?: number } = {}) => (
    <Field label={label} note={note}>
      {(id) => (
        <span className="flex items-center gap-2">
          <Input
            id={id}
            type="number"
            min={0}
            placeholder={usual}
            value={t[key] === null ? "" : Math.round(t[key] * per)}
            onChange={(e) => set({ [key]: e.target.value.trim() === "" ? null : Math.max(0, Math.round(Number(e.target.value))) / per } as Partial<Tuning>)}
            className="w-32!"
          />
          {unit && <span className="text-[0.8125rem] text-faint">{unit}</span>}
        </span>
      )}
    </Field>
  );
  /** One of the files that help the model, or none of them. */
  const file = (key: "eyes" | "helper", label: string, all: Extra[], none: string) => (
    <Field label={label}>
      {(id) => (
        <Select
          id={id}
          value={t[key] === null ? "first" : t[key] || "none"}
          options={[["first", `${all[0].label || "The one that is there"} (${size(all[0].size)})`], ...all.slice(1).map((e) => [e.path, `${e.label || e.path} (${size(e.size)})`] as [string, string]), ["none", none]]}
          onPick={(v) => set({ [key]: v === "first" ? null : v === "none" ? "" : v } as Partial<Tuning>)}
        />
      )}
    </Field>
  );
  const exact = (note: string) => (
    <Field label="How exactly it remembers" note={note}>
      {(id) => (
        <Select<"" | "f16" | "q8" | "q4">
          id={id}
          value={t.exact === "f16" ? "" : (t.exact ?? "")}
          options={[["", "Exactly"], ["q8", "Half the memory"], ["q4", "A quarter of the memory"]]}
          onPick={(v) => set({ exact: v || null })}
        />
      )}
    </Field>
  );
  const intel = m.runs === "openvino";
  const strata = m.runs === "strata";
  const few = intel || strata || m.runs === "mlx";
  const remember = amount("remember", "RAM for chats", `Keeps what it has read, so that going on with a chat is quick.${intel ? " OpenVINO counts in whole GB." : ""}`, { unit: "MB" });
  const guess = (way: Ahead, on: boolean) => set({ ahead: on ? [...t.ahead, way] : t.ahead.filter((a) => a !== way) });
  const { facts } = m;
  return (
    <Dialog
      title={`Settings of ${m.title}`}
      width="42rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" className="mr-auto" tip={few ? "As the app sets it" : "llama.cpp decides everything"} disabled={busy} onClick={() => save({})}>
            Everything by itself
          </Button>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} onClick={() => save(t)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-soft">{intel || strata ? `${TITLES[m.runs]} finds most settings for this computer by itself, so there is little to set.${strata ? " With another memory it first makes the model ready again, and that can take some minutes." : ""}` : few ? "MLX always works with the whole graphics part of the Mac, so there is little to set." : "Optimize finds good values for most of this in one click. Whatever you leave empty is decided anew at every start."}</p>
        {m.tuned_at && <Notice>If you change something here, the numbers that Optimize measured no longer hold.</Notice>}
        {!few && (choice || t.engine) && (
          <Field label="Which program runs it" note="Betelgeuse was made for the RTX 30 series. The settings here count for both, and Optimize works with llama.cpp.">
            {(id) => (
              <Select<Runs>
                id={id}
                value={t.engine ?? "llama"}
                options={[["llama", TITLES.llama], ["betelgeuse", TITLES.betelgeuse]]}
                onPick={(engine) => set({ engine: engine === "llama" ? undefined : engine })}
              />
            )}
          </Field>
        )}
        <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
          {amount("context", "Memory of the conversation", `Up to ${brief(facts.context)} for this model. More of it needs more memory.`, { unit: "tokens", usual: "32768" })}
          {amount("at_once", "Answers at the same time", "They share the memory of the conversation: with 2, each chat has half of it.", { usual: "1" })}
          {amount("idle_minutes", "Leaves the memory after", "When nobody asks it anything. 0: it stays until you stop it.", { unit: "minutes", usual: String(idle) })}
          {m.eyes.length > 0 && file("eyes", "The part that sees pictures", m.eyes, "None")}
          {few && !strata && remember}
          {few && !intel && !strata && exact("Less exact needs less memory, answers can get worse, and they come one after the other.")}
        </div>
        {m.eyes.length > 0 && t.eyes !== "" && <Switch on={t.eyes_in_ram} onChange={(eyes_in_ram) => set({ eyes_in_ram })} label="The processor looks at pictures" note={`Leaves more of ${one ? "what the graphics part may use" : "the graphics card"} to the rest. Pictures then take longer.`} />}
        {intel && <Switch on={t.card_layers === 0} onChange={(on) => set({ card_layers: on ? 0 : null })} label="Only the processor works" note="Otherwise OpenVINO takes the graphics by Intel, if this computer has any." />}
        {!few && (
          <Fold title="More" note="graphics, processor, guessing ahead">
            <div className="flex flex-col gap-5 pt-1">
              <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
                {amount("card_layers", one ? "Layers for the graphics part" : "Layers on the graphics card", `It has ${facts.layers}. Empty: as many as fit. 0: only the processor works.`)}
                {amount("card_spare", one ? "Stays free for the rest" : "Stays free on the card", "For the system and other programs.", { unit: "MB", usual: one ? "512" : "1024" })}
                {m.need.experts && (
                  <>
                    <Field label="Where its experts are" note={one ? "Only a few of them work on each word." : "Only a few of them work on each word, so they can stay in RAM."}>
                      {(id) => (
                        <Select<Tuning["experts"]>
                          id={id}
                          value={t.experts}
                          options={
                            one
                              ? [["auto", "With the graphics part if they fit"], ["ram", "With the processor"], ["layers", "With the graphics part, as many as fit"]]
                              : [["auto", "On the card if they fit, otherwise in RAM"], ["ram", "In RAM"], ["layers", "On the card, layer by layer, as many as fit"]]
                          }
                          onPick={(experts) => set({ experts })}
                        />
                      )}
                    </Field>
                    {amount("processor_share", "Experts the processor works on", one ? "Of those that are with it. Empty: llama.cpp decides." : "Of those that are in RAM. Empty: llama.cpp decides.", { unit: "%", per: 100 })}
                  </>
                )}
                {amount("threads", "Threads for writing", "Matters when the processor works on it too.")}
                {amount("reading_threads", "Threads for reading", "Empty: as many as for writing.")}
                {amount("micro_batch", "Tokens read at once", "More reads faster and needs more memory.")}
                {amount("batch", "Tokens given to it in one go", "At least as many as it reads at once.")}
              </div>
              <fieldset className="flex flex-col gap-2.5">
                <legend className="mb-1 text-[0.8125rem] font-medium">Guess the next words</legend>
                <p className="-mt-1 text-[0.8125rem] text-faint">The model then only has to check them. Its answer stays the same and can come faster.</p>
                <Switch on={t.ahead.includes("repeats")} onChange={(on) => guess("repeats", on)} label="From what was said before" note="Helps when it writes code again with small changes." />
                {facts.predicts && <Switch on={t.ahead.includes("own")} onChange={(on) => guess("own", on)} label="With the part of the model that is made for it" />}
                {m.helpers.length > 0 && <Switch on={t.ahead.includes("helper")} onChange={(on) => guess("helper", on)} label="With a small model beside it" />}
                <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
                  {t.ahead.length > 0 && amount("ahead_most", "Words it guesses at most", "Each time, before they are checked.")}
                  {m.helpers.length > 1 && file("helper", "The small model", m.helpers, "None")}
                </div>
              </fieldset>
              <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2">
                {exact("Less exact needs less memory, and answers can get worse. Optimize never changes this.")}
                <Field label="How it is loaded">
                  {(id) => (
                    <Select<"" | "map" | "read" | "lock">
                      id={id}
                      value={t.load ?? ""}
                      options={[["", "llama.cpp decides"], ["map", "As a mapped file, quick to start"], ["read", "Read into memory once"], ["lock", "Read, and it stays in memory"]]}
                      onPick={(v) => set({ load: v || null })}
                    />
                  )}
                </Field>
                {remember}
              </div>
              <Field label="More options of llama-server" note={at.id ? `They can name files on ${at.name}, so they are only typed there.` : "As its documentation writes them. A few are closed, because the app needs them itself."}>
                {(id) => <Input id={id} value={t.extra} disabled={!!at.id} placeholder="--top-k 20" onChange={(e) => set({ extra: e.target.value })} className="font-mono text-[0.85rem]" />}
              </Field>
            </div>
          </Fold>
        )}
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}
