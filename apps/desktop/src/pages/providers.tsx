import {
  Check, CircleCheck, ExternalLink, EyeOff, FileCode, KeyRound, ListChecks, Minus, MoreHorizontal, Pencil, Plug, Plus, RefreshCw, ShieldAlert, ShieldCheck, Trash2, X, Zap,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Problem, asProblem, atKey, call, get, patch, post, remove } from "../lib/api";
import { useData } from "../lib/data";
import { brief, day, number, plural, took, until, when } from "../lib/format";
import { Outside } from "../lib/markdown";
import { THIS_PC } from "../lib/pcs";
import { usePlace } from "../lib/route";
import { change } from "../lib/state";
import type { Account, Privacy, Proof, Provider, RefreshReport, State, Tier } from "../lib/types";
import { isShort, sourceWord, unitText } from "../lib/words";
import {
  Badge, Button, Card, Dialog, Dot, Empty, Field, Fold, IconButton, Input, Link, Loading, Menu, Notice, Page, Pop, Switch, TextArea, type Tone, Trouble, ask, attempt, cx, toast,
} from "../ui";
import { Levels } from "./chat/inspector";
import { type Made, ServiceForm } from "./service";

/** The models on this computer and on the others of the user. They have a page of their own. */
const isPc = (id: string) => id === THIS_PC || id.startsWith("pc_");

export function PrivacyBadge({ privacy }: { privacy: Privacy }) {
  const [tone, text, icon]: [Tone, string, typeof EyeOff] =
    privacy.trains_on_data === true
      ? ["warn", "Learns from your text", ShieldAlert]
      : privacy.trains_on_data === false && privacy.keeps_data === false
        ? ["good", "Keeps nothing", ShieldCheck]
        : privacy.trains_on_data === false
          ? ["good", "Does not learn from your text", ShieldCheck]
          : ["plain", "Does not say what it does with text", EyeOff];
  return (
    <Badge tone={tone} icon={icon} tip={privacy.note ?? undefined}>
      {text}
    </Badge>
  );
}

const CONFIDENCE: Record<string, [Tone, string, string]> = {
  checked: ["good", "Free part proven", "The provider's own list or documentation proves what is free, and what happens when it is used up."],
  partly: ["warn", "Partly proven", "Some of it is only clear after signing in, or depends on your account. Read the notes."],
  unclear: ["bad", "Unclear offer", "The provider's pages contradict each other. The app uses only what cannot cost money."],
  none: ["warn", "Nothing free now", "It had free models before, and may have some again. Until then there is nothing to use."],
};

export function Limits({ limits }: { limits: Tier["limits"] }) {
  if (!limits.length) return <p className="text-[0.8125rem] text-faint">The provider publishes no limits.</p>;
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1 text-[0.8125rem] text-soft">
      {limits.map((l, i) => (
        <li key={i} data-tip={l.note ?? `This number comes ${sourceWord[l.source] ?? l.source}.`}>
          <b className="font-medium text-text">{l.limit === null ? "?" : brief(l.limit)}</b> {unitText(l)}
          {l.scope === "model" && (l.differs ? " for each model, some have their own number" : " for each model")}
          {l.source === "assumed" && " (our guess)"}
        </li>
      ))}
    </ul>
  );
}

/** Where the questions and the key go. */
const host = (p: Provider) => {
  try {
    return new URL(p.base_url).host;
  } catch {
    return p.base_url;
  }
};

// Connecting -------------------------------------------------------------------------------------

function Connect({ p, account, onClose }: { p: Provider; account?: Account; onClose: () => void }) {
  // After an alarm the user has to say again what the account has. Nothing is filled in for them.
  const alarm = account?.facts.alarm;
  const [tier, setTier] = useState(alarm && p.tiers.length > 1 ? "" : account?.facts.tier || p.tiers[0]?.id || "");
  const [funded, setFunded] = useState<boolean | null>(alarm ? null : (account?.facts.funded ?? null));
  const setting = p.overage.kind === "setting" ? (p.overage.setting ?? "") : "";
  const [off, setOff] = useState(!!setting && !!account?.facts.settings_off.includes(setting));
  const [key, setKey] = useState("");
  const [label, setLabel] = useState(account?.label ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const [made, setMade] = useState<Made | null>(null);
  const plan = p.tiers.find((t) => t.id === tier);
  const asksFunded = !!plan && (plan.asks_money || (!!alarm && p.tiers.length === 1));
  const submit = async () => {
    setBusy(true);
    setError(null);
    const input = {
      provider_id: p.id,
      tier,
      funded: asksFunded ? funded : undefined,
      settings_off: setting && off ? [setting] : [],
      label: label.trim() || undefined,
      key: key.trim() || undefined,
    };
    try {
      if (account) {
        await patch(`/accounts/${account.id}`, input);
        toast("Saved.");
        onClose();
      } else setMade(await post<Made>("/providers/connect", input));
    } catch (e) {
      setError(atKey(e));
    }
    setBusy(false);
  };
  if (made) return <Connected name={p.name} made={made} onClose={onClose} />;
  const ready = (!p.needs_key || !!account || key.trim().length > 0) && !!plan && (!asksFunded || funded !== null);
  return (
    <Dialog
      title={account ? `${p.name}: ${account.label}` : `Connect ${p.name}`}
      onClose={onClose}
      width="38rem"
      footer={
        <>
          <span className="mr-auto flex items-center gap-1.5 text-[0.8125rem] text-faint">
            <KeyRound size={13} aria-hidden /> The key goes into your system's own safe for passwords, not into the app's files.
          </span>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!ready} onClick={submit}>
            {account ? "Save" : "Connect"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {!account && (
          <div className="flex flex-col gap-2 text-sm">
            <p>{p.summary}</p>
            {(p.notes.length > 0 || p.overage_note || p.privacy.note) && (
              <ul className="flex list-disc flex-col gap-1 pl-4.5 text-[0.8375rem] text-soft marker:text-faint">
                {p.notes.map((n) => (
                  <li key={n}>{n}</li>
                ))}
                {p.overage_note && <li>{p.overage_note}</li>}
                {p.privacy.note && <li>{p.privacy.note}</li>}
              </ul>
            )}
          </div>
        )}
        {p.own && (
          <Notice tone="warn">
            This provider did not come with the app. Its description is a file in the app's folder, written by you or by whoever made it. Your questions{p.needs_key && " and your key"} go to <b className="font-medium">{host(p)}</b>.
          </Notice>
        )}
        {alarm && <Notice tone="bad">{alarm.replace(/ Say which plan.*$/, "")} Look at the account there, then choose what it really has.</Notice>}
        {p.tiers.length > 1 && (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1.5 text-[0.8125rem] font-medium">What does your account have?</legend>
            {p.tiers.map((t) => (
              <label key={t.id} className={cx("flex items-start gap-3 rounded-xl border p-3 transition-colors", tier === t.id ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
                <input type="radio" name="tier" className="mt-1 accent-accent" checked={tier === t.id} onChange={() => setTier(t.id)} />
                <span className="min-w-0 flex-1">
                  <span className="text-sm font-medium">{t.label}</span>
                  {t.unlock && <span className="block text-[0.8125rem] text-soft">{t.unlock}</span>}
                  {t.class === "PAID" ? <span className="block text-[0.8125rem] text-warn">Costs money, so the app will not use it in strict free mode.</span> : <Limits limits={t.limits} />}
                </span>
              </label>
            ))}
          </fieldset>
        )}
        {asksFunded && (
          <fieldset>
            <legend className="mb-1.5 text-[0.8125rem] font-medium">Is there money or a payment card on this account?</legend>
            <div className="flex gap-4 text-sm">
              {([[false, "No"], [true, "Yes"]] as const).map(([v, text]) => (
                <label key={text} className="flex items-center gap-2">
                  <input type="radio" name="funded" className="accent-accent" checked={funded === v} onChange={() => setFunded(v)} /> {text}
                </label>
              ))}
            </div>
            <p className="mt-1 text-[0.8125rem] text-faint">The app needs to know this to be sure that nothing can be charged.</p>
          </fieldset>
        )}
        {setting && <Switch on={off} onChange={setOff} label={`I have switched off “${setting}” in this account`} note="While it is on, the provider goes on with paid use when the free part is used up. The app then leaves this account alone." />}
        {p.needs_key && (
          <Field
            label={account ? "New key" : "API key"}
            note={
              account ? (
                "Leave it empty to keep the present one."
              ) : p.key_url ? (
                <>
                  You make it here: <Outside href={p.key_url}>{p.key_url.replace("https://", "")}</Outside>. The app sends it only to {host(p)}.
                </>
              ) : (
                <>
                  You make it in your account at <Outside href={p.website}>{p.website.replace("https://", "")}</Outside>. The app sends it only to {host(p)}.
                </>
              )
            }
          >
            {(id) => <Input id={id} type="password" autoComplete="off" autoFocus={!account} value={key} onChange={(e) => setKey(e.target.value)} onKeyDown={(e) => e.key === "Enter" && ready && void submit()} />}
          </Field>
        )}
        <Field label="Your name for it" note="Only for you, for example when you have two accounts for different work.">
          {(id) => <Input id={id} value={label} placeholder={p.name} onChange={(e) => setLabel(e.target.value)} />}
        </Field>
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}

interface Tried {
  model: string;
  text: string;
  latency_ms: number;
}
function Connected({ name, made, own, onClose }: { name: string; made: Made; own?: boolean; onClose: () => void }) {
  const [tried, setTried] = useState<Tried | null>(null);
  const [error, setError] = useState<Problem | null>(null);
  const [busy, setBusy] = useState(false);
  const [free, models] = [made.report?.free ?? 0, made.report?.models ?? 0];
  const test = async () => {
    setBusy(true);
    setError(null);
    try {
      setTried(await post<Tried>("/providers/verify", { account_id: made.account.id }));
    } catch (e) {
      setError(asProblem(e));
    }
    setBusy(false);
  };
  return (
    <Dialog title={`${name} is connected`} onClose={onClose} footer={<Button kind="main" onClick={onClose}>Done</Button>}>
      <div className="flex flex-col gap-4 text-sm">
        <div className="flex items-center gap-3">
          <CircleCheck size={22} aria-hidden className="shrink-0 text-good" />
          <p>
            {plural(models, "model")} listed, <b className="font-medium">{free === models ? "all of them" : `${number(free)} of them`} free</b> for you.
            {free < models && " The rest is not proven to be free, so strict free mode never uses it."}
          </p>
        </div>
        {made.account.note && <Notice tone="warn">{made.account.note}</Notice>}
        {free > 0 && !tried && (
          <div className="flex items-center gap-3">
            <Button icon={Zap} busy={busy} onClick={test}>
              Try it
            </Button>
            <span className="text-soft">
              {made.account.status === "UNVERIFIED" && made.account.has_key && "This provider shows its list to everybody, so only an answer proves that the key works. "}
              Sends one tiny question.{!own && " It uses one request of your free allowance."}
            </span>
          </div>
        )}
        {tried && (
          <Notice tone="good">
            {tried.model} answered “{tried.text.trim().slice(0, 120)}” in {took(tried.latency_ms)}.
          </Notice>
        )}
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}

// The user's accounts ----------------------------------------------------------------------------

function AccountCard({ a, p, onEdit, onProfile }: { a: Account; p: Provider; onEdit: () => void; onProfile: () => void }) {
  const here = isPc(p.id);
  const [busy, setBusy] = useState("");
  const work = async (what: string, job: () => Promise<unknown>) => {
    setBusy(what);
    await attempt(job);
    setBusy("");
  };
  const refresh = () =>
    work("refresh", async () => {
      const [r] = await post<{ report?: RefreshReport }[]>("/models/refresh", { account_id: a.id });
      const report = (r as unknown as { report: RefreshReport }).report;
      const news = report.new_free.length ? ` New: ${report.new_free.slice(0, 3).join(", ")}${report.new_free.length > 3 ? " and more" : ""}.` : "";
      toast(`${plural(report.free, "free model")} of ${report.models}.${news}`);
    });
  const test = () =>
    work("test", async () => {
      const t = await post<Tried>("/providers/verify", { account_id: a.id });
      toast(`${t.model} answered in ${took(t.latency_ms)}.`);
    });
  const prove = () =>
    work("test", async () => {
      const made = await post<Proof>("/providers/prove", { account_id: a.id });
      const [good, asked] = score(made);
      toast(good === asked ? "Everything that was asked works." : `${good} of ${asked} work. The list below says what does not.`, good === asked ? "good" : "bad");
    });
  const plan = p.tiers.find((t) => t.id === a.facts.tier);
  const limited = a.levels.filter((l) => l.limit !== null && l.window !== "in_flight");
  const long = limited.filter((l) => !isShort(l.window) || l.used > 0);
  const main = long.length ? long : limited;
  const tone: Tone = a.status === "FAILED" ? "bad" : a.ready > 0 ? "good" : "warn";
  return (
    <Card className="p-4">
      <div className="flex flex-wrap items-start gap-3">
        <div className="min-w-0 flex-1">
          <h3 className="flex items-center gap-2 text-[0.95rem]">
            <Dot tone={p.enabled ? tone : "plain"} label={a.status === "FAILED" ? "does not work" : a.ready > 0 ? "ready" : "nothing ready"} />
            {p.name}
            {a.label !== p.name && <span className="truncate font-normal text-soft">{a.label}</span>}
            {p.simulated && <Badge tone="warn">practice</Badge>}
          </h3>
          <p className="mt-0.5 text-[0.8375rem] text-soft">
            <Link to={`/models?provider=${p.id}`} className="no-underline hover:underline">
              {a.ready} of {plural(a.free, "free model")} ready
            </Link>
            {here ? p.id !== THIS_PC && " · one of your PCs" : plan && !p.simulated && ` · ${plan.label}`}
            {a.status === "UNVERIFIED" ? (a.has_key ? " · the key was not tried yet" : " · not tried yet") : a.verified_at && !here && ` · checked ${when(a.verified_at)}`}
          </p>
        </div>
        {!p.simulated && (
          <div className="flex items-center gap-1">
            <Button small icon={Zap} busy={busy === "test"} disabled={!a.ready} onClick={test} tip="Sends one tiny question">
              Try it
            </Button>
            {here ? (
              <Link to={p.id === THIS_PC ? "/pcs" : `/pcs/${p.id}`} className="px-2 text-[0.8125rem]">
                Look after them
              </Link>
            ) : (
              <IconButton small icon={RefreshCw} label="Read the list of models again" disabled={!!busy} onClick={refresh} />
            )}
            <Pop role="menu" align="end" label="Account" trigger={(t) => <IconButton small icon={MoreHorizontal} label="More" {...t} />}>
              {(close) => (
                <Menu
                  close={close}
                  items={[
                    { label: "Full check", icon: ListChecks, note: "Answers, tools and fixed formats, with up to four small questions", pick: () => void prove() },
                    !here && { label: "Change", icon: Pencil, note: p.from_form ? "Address, key, name" : "Plan, key, name", pick: onEdit },
                    p.from_form && { label: "Edit the profile", icon: FileCode, note: "Limits, prices and models as text", pick: onProfile },
                    // The others are switched on and off in the list of all providers.
                    (here || p.from_form) && { label: p.enabled ? "Switch off" : "Switch on", icon: EyeOff, note: "Whether its models may be used at all", pick: () => attempt(() => patch(`/providers/${p.id}`, { enabled: !p.enabled })) },
                    !here && {
                      label: "Remove",
                      icon: Trash2,
                      bad: true,
                      pick: async () => {
                        const text = p.from_form ? "The app forgets its address, and its key is deleted from this computer." : "The key is deleted from this computer. Your account at the provider stays as it is.";
                        const yes = await ask({ title: `Remove ${a.label}?`, text, yes: "Remove", bad: true });
                        if (yes !== null) await attempt(() => remove(p.from_form ? `/services/${p.id}` : `/accounts/${a.id}`), "Removed.");
                      },
                    },
                  ]}
                />
              )}
            </Pop>
          </div>
        )}
      </div>
      {!p.enabled && (
        <Notice
          tone="warn"
          className="mt-3"
          action={
            <Button small onClick={() => attempt(() => patch(`/providers/${p.id}`, { enabled: true }))}>
              Switch on
            </Button>
          }
        >
          Switched off, so nothing of it is used.{p.own && ` It did not come with the app, and your questions would go to ${host(p)}.`}
        </Notice>
      )}
      {a.note && (
        <Notice
          tone={a.status === "FAILED" ? "bad" : "warn"}
          className="mt-3"
          action={
            a.status === "FAILED" &&
            !p.simulated &&
            !here && (
              <Button small icon={p.from_form ? Pencil : KeyRound} onClick={onEdit}>
                {p.from_form ? "Change" : "Enter the key"}
              </Button>
            )
          }
        >
          {a.note}
        </Notice>
      )}
      {a.facts.alarm && (
        <Notice
          tone="bad"
          className="mt-3"
          action={
            <Button small icon={Pencil} onClick={onEdit}>
              Change
            </Button>
          }
        >
          {a.facts.alarm} Until then nothing of it is used.
        </Notice>
      )}
      {p.from_form && a.listed > 0 && !a.free && (
        <p className="mt-2 text-[0.8375rem] text-soft">{plural(a.listed, "model")} listed. None is known to be free, so strict free mode uses none of them.</p>
      )}
      {!a.ready && a.rests_until && <p className="mt-2 text-[0.8375rem] text-warn">Resting. Back {until(a.rests_until)}.</p>}
      {a.blocked && a.blocked.models > 0 && a.ready < a.free && !a.facts.alarm && a.status !== "FAILED" && (
        <p className="mt-2 text-[0.8375rem] text-soft">
          {plural(a.blocked.models, "model")} not ready: {a.blocked.why}
        </p>
      )}
      {a.proof && <Proven proof={a.proof} />}
      {main.length > 0 && (
        <div className="mt-3">
          <Levels levels={main.slice(0, 4)} />
          {main.length > 4 && (
            <div className="mt-2">
              <Fold title={`${main.length - 4} more limits`}>
                <Levels levels={main.slice(4)} />
              </Fold>
            </div>
          )}
        </div>
      )}
    </Card>
  );
}

const STEPS = { answer: "Answers", tools: "Uses tools", format: "Keeps a fixed format" };
const score = (p: Proof) => [p.steps.filter((s) => s.ok).length, p.steps.filter((s) => s.ok !== null).length] as const;
function Proven({ proof }: { proof: Proof }) {
  const [good, asked] = score(proof);
  return (
    <div className="mt-2 text-[0.8375rem]">
      <Fold title={<span className="font-normal text-soft">{asked ? `Full check ${when(proof.at)}: ${good === asked ? "all works" : `${good} of ${asked} work`}` : `Full check ${when(proof.at)}: nothing could be asked`}</span>}>
        <ul className="flex flex-col gap-1.5 pt-1">
          {proof.steps.map((s) => (
            <li key={s.what} className="flex gap-2">
              {s.ok === null ? <Minus size={15} aria-label="not asked" className="mt-0.5 shrink-0 text-faint" /> : s.ok ? <Check size={15} aria-label="works" className="mt-0.5 shrink-0 text-good" /> : <X size={15} aria-label="does not work" className="mt-0.5 shrink-0 text-bad" />}
              <span>
                <span className="font-medium">{STEPS[s.what]}</span>
                {s.model && <span className="text-soft"> · {s.model}{s.ms !== null && `, ${took(s.ms)}`}</span>}
                <span className="block text-soft">{s.note}</span>
              </span>
            </li>
          ))}
        </ul>
      </Fold>
    </div>
  );
}

// Providers to connect ---------------------------------------------------------------------------

function ProviderRow({ p, state, onConnect, onProfile }: { p: Provider; state: State; onConnect: () => void; onProfile: () => void }) {
  const [tone, word, tip] = CONFIDENCE[p.confidence] ?? ["plain", "", ""];
  const research = p.uses.length > 0 && !p.uses.includes(state.settings.cost.use_case);
  return (
    <li className="border-b border-line px-4 py-3.5 last:border-0">
      <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
        <div className="min-w-64 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-[0.95rem]">{p.name}</h3>
            {(p.first || p.good_start) && <Badge tone="accent">{p.first ? "Start here" : "Good start"}</Badge>}
            {p.own && <Badge tone="warn" tip={`Its description is a file in the app's folder. Questions go to ${host(p)}.`}>Not from the app</Badge>}
            {p.confidence !== "none" && <Badge>{p.class_label}</Badge>}
            {word && (
              <Badge tone={tone} tip={tip}>
                {word}
              </Badge>
            )}
            <PrivacyBadge privacy={p.privacy} />
          </div>
          <p className="mt-1 text-sm text-soft">{p.summary}</p>
          {p.promotion_ends && <p className="mt-0.5 text-[0.8125rem] text-warn">Ends on {day(Date.parse(p.promotion_ends))}.</p>}
        </div>
        <div className="flex items-center gap-1">
          <Button kind={p.accounts.length || p.confidence === "none" ? "plain" : "main"} small icon={p.accounts.length ? Plus : Plug} onClick={onConnect}>
            {p.accounts.length ? "One more account" : "Connect"}
          </Button>
          <Pop role="menu" align="end" label={p.name} trigger={(t) => <IconButton small icon={MoreHorizontal} label={`More for ${p.name}`} {...t} />}>
            {(close) => (
              <Menu
                close={close}
                items={[
                  { label: p.enabled ? "Switch off" : "Switch on", icon: EyeOff, note: "Whether its models may be used at all", pick: () => attempt(() => patch(`/providers/${p.id}`, { enabled: !p.enabled })) },
                  { label: "Edit the profile", icon: FileCode, note: "Limits, prices and addresses as text", pick: onProfile },
                ]}
              />
            )}
          </Pop>
        </div>
      </div>
      <div className="mt-1.5">
        <Fold title={<span className="font-normal text-soft">Limits, rules and sources</span>}>
          <div className="flex flex-col gap-3 pt-1 text-[0.8375rem]">
            {p.tiers.map((t) => (
              <div key={t.id}>
                <div className="font-medium">{t.label}</div>
                {t.unlock && <p className="text-soft">{t.unlock}</p>}
                {t.class === "PAID" ? <p className="text-warn">Costs money. Not used in strict free mode.</p> : <Limits limits={t.limits} />}
              </div>
            ))}
            {p.overage_note && <Fact name="When it is used up">{p.overage_note}</Fact>}
            {p.privacy.note && <Fact name="Your text">{p.privacy.note}</Fact>}
            {p.notes.length > 0 && (
              <Fact name="Good to know">
                <ul className="list-disc pl-4">
                  {p.notes.map((n) => (
                    <li key={n}>{n}</li>
                  ))}
                </ul>
              </Fact>
            )}
            <p className="flex flex-wrap gap-x-4 gap-y-1">
              {[["Website", p.website], ["Prices", p.price_url], ...p.docs.map((d, i) => [`Documentation${i ? ` ${i + 1}` : ""}`, d])].map(([name, url]) => (
                <Outside key={name} href={url} className="inline-flex items-center gap-1">
                  {name} <ExternalLink size={12} aria-hidden />
                </Outside>
              ))}
              <span className="text-faint">Read on {day(Date.parse(p.checked))}.</span>
            </p>
          </div>
        </Fold>
      </div>
      {research && (
        <Notice
          tone="warn"
          className="mt-2"
          action={
            <Button
              small
              onClick={async () => {
                const yes = await ask({ title: "Use it for research only?", text: `${p.name} allows its free models only for trying out and research, not for daily work. If this is what you do, the app may use it. The choice holds for all providers with such a rule.`, yes: "Yes, research" });
                if (yes !== null) await attempt(() => change({ cost: { use_case: "research", classes: [...new Set([...state.settings.cost.classes, "RESEARCH_ONLY"])] } }));
              }}
            >
              That is my use
            </Button>
          }
        >
          Its terms allow research only, so it stays off.
        </Notice>
      )}
    </li>
  );
}
const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <div>
    <div className="font-medium">{name}</div>
    <div className="text-soft">{children}</div>
  </div>
);

const TEMPLATE = `# A provider of your own. Everything the app needs to know about it stands here.
# "listed" means: only the models below that say free = true are ever used.
schema = 1
id = "my-provider"
name = "My provider"
version = "${new Date().toISOString().slice(0, 10)}"
summary = "What it gives for free."
website = "https://example.com"
protocol = "openai_chat"
base_url = "https://api.example.com/v1"
class = "RECURRING_FREE"
overage = { kind = "stops" }
overage_note = "What happens when the free part is used up."
pricing = { proof = "listed", url = "https://example.com/pricing", checked = "${new Date().toISOString().slice(0, 10)}" }

[discovery]
path = "/models"
needs_key = true

[defaults]
streaming = true

[[tier]]
id = "free"
label = "Free account"
funded = false
limit = [{ metric = "requests", window = "day", limit = 50, scope = "account", source = "user" }]

[[model]]
id = "name-of-the-model"
free = true
caps = { context_window = 32000, tools = true }
`;

function ProfileEditor({ id, name, onClose }: { id: string | null; name: string; onClose: () => void }) {
  const [text, setText] = useState(id ? "" : TEMPLATE);
  const [changed, setChanged] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!id) return;
    get<{ text: string; changed: boolean }>(`/providers/${id}/profile`).then(
      (p) => {
        setText(p.text);
        setChanged(p.changed);
      },
      (e) => setError(asProblem(e)),
    );
  }, [id]);
  const work = async (job: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await job();
      onClose();
    } catch (e) {
      setError(asProblem(e));
    }
    setBusy(false);
  };
  return (
    <Dialog
      title={id ? `Profile of ${name}` : "Write a profile"}
      width="56rem"
      onClose={onClose}
      footer={
        <>
          {changed && (
            <Button kind="quiet" className="mr-auto" onClick={() => work(() => remove(`/providers/${id}/profile`))}>
              Back to the one from the app
            </Button>
          )}
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} onClick={() => work(() => call("POST", "/profiles", { text }))}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm text-soft">
          Prices, limits and addresses are plain text, so you can correct them when a provider changes something. Your version is kept in the app's data folder and is used instead of the one that came with the app.
        </p>
        {error && <Trouble error={error} />}
        <TextArea most={460} aria-label="Profile" value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} className="font-mono text-[0.82rem]! leading-relaxed whitespace-pre" />
      </div>
    </Dialog>
  );
}

export default function Providers({ state }: { state: State }) {
  const { data, error, reload } = useData<Provider[]>("/providers", "providers", "models", "usage", "settings");
  const [connect, setConnect] = useState<{ p: Provider; a?: Account } | null>(null);
  const [profile, setProfile] = useState<{ id: string | null; name: string } | null>(null);
  const [service, setService] = useState<{ id: string | null; hasKey: boolean } | null>(usePlace().query.has("own") ? { id: null, hasKey: false } : null);
  const [made, setMade] = useState<Made | null>(null);
  const [busy, setBusy] = useState(false);
  if (!data) return <main className="flex-1">{error ? <Trouble error={error} retry={reload} /> : <Loading />}</main>;
  const mine = data.flatMap((p) => p.accounts.map((a) => ({ p, a }))).filter((m) => !isPc(m.p.id) || m.a.listed > 0);
  const real = mine.filter((m) => !m.p.simulated);
  const others = data.filter((p) => !p.simulated && !p.from_form && !isPc(p.id));
  return (
    <Page
      title="Providers"
      about="Each of these gives models away for free, within limits. Connect as many as you like: the app adds the free parts up and never uses anything that costs money. A service or a program of your own can join them."
      actions={
        <>
          <Button icon={Plus} onClick={() => setService({ id: null, hasKey: false })}>
            Add your own
          </Button>
          {real.length > 0 && (
            <Button
              icon={RefreshCw}
              busy={busy}
              onClick={async () => {
                setBusy(true);
                await attempt(() => post("/models/refresh", {}), "All lists are up to date.");
                setBusy(false);
              }}
            >
              Read all lists again
            </Button>
          )}
        </>
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      <section aria-label="Your accounts" className="flex flex-col gap-3">
        <h2 className="text-base">Your accounts</h2>
        {real.length === 0 && (
          <Empty icon={Plug} title="No account yet">
            Take one from the list below. Google AI Studio is the one to begin with: one free key, eight models, no card. Google learns from what you send there, and people may read it, so keep private things out. In the EEA, Switzerland and the United Kingdom apps may use only its paid part: begin with OpenRouter or Groq there. Without any account, models can run <Link to="/pcs">on this computer</Link>.
          </Empty>
        )}
        <div className="grid gap-3 lg:grid-cols-2">
          {mine.map(({ p, a }) => (
            <AccountCard key={a.id} a={a} p={p} onEdit={() => (p.from_form ? setService({ id: p.id, hasKey: a.has_key }) : setConnect({ p, a }))} onProfile={() => setProfile({ id: p.id, name: p.name })} />
          ))}
        </div>
      </section>
      <section aria-label="All providers" className="flex flex-col gap-3">
        <h2 className="text-base">All providers</h2>
        <Card>
          <ul>
            {others.map((p) => (
              <ProviderRow key={p.id} p={p} state={state} onConnect={() => setConnect({ p })} onProfile={() => setProfile({ id: p.id, name: p.name })} />
            ))}
          </ul>
        </Card>
      </section>
      {connect && <Connect p={connect.p} account={connect.a} onClose={() => setConnect(null)} />}
      {service && (
        <ServiceForm
          {...service}
          onClose={() => setService(null)}
          onMade={setMade}
          onProfile={() => {
            setService(null);
            setProfile({ id: null, name: "" });
          }}
        />
      )}
      {made && <Connected own name={made.account.label} made={made} onClose={() => setMade(null)} />}
      {profile && <ProfileEditor id={profile.id} name={profile.name} onClose={() => setProfile(null)} />}
    </Page>
  );
}
