// Where models come from: the list of this app, seen with what the computer has, and everything on Hugging Face.

import { Check, Download, ExternalLink } from "lucide-react";
import { type ReactNode, useState } from "react";
import { query } from "../../lib/api";
import { useData } from "../../lib/data";
import { brief, compact, dayOf, size } from "../../lib/format";
import { TITLES, fitOf, repoOf, smallest, sum } from "../../lib/local";
import { Outside } from "../../lib/markdown";
import { useAt } from "../../lib/pcs";
import type { FoundRepo, LocalPick, LocalView, Remote, RepoPage, Runs } from "../../lib/types";
import { Badge, Button, Card, Dialog, Fold, Loading, Notice, Search, Segments, Switch, Trouble, cx } from "../../ui";
import { Abilities } from "./model";

/** Orders the files of a model, and the program that runs it if that is missing. True when it is on its way. */
export type Bring = (name: string, repo: string, files: Remote[], runs?: Runs) => Promise<boolean>;

const best = (which: string, pc: string): [string, string] =>
  which === "quick" ? ["Quickest", "Smaller, and it answers faster."] : [`Best for ${pc}`, "The strongest one in this list that still runs well there."];

interface Offered {
  title: string;
  badges: ReactNode;
  about: string;
  line: string;
  page: string;
  here: boolean;
  coming: boolean;
  /** Its button stands out. */
  main?: boolean;
  held?: boolean;
  get: () => Promise<unknown>;
}
/** One model that can come to this computer. */
export function Offer({ title, badges, about, line, page, here, coming, main, held, get }: Offered) {
  const [busy, setBusy] = useState(false);
  return (
    <li className="flex flex-wrap items-start gap-x-4 gap-y-2 border-b border-line px-4 py-3 last:border-0">
      <div className="min-w-64 flex-1">
        <h3 className="flex flex-wrap items-center gap-2 text-[0.95rem]">
          {title}
          {badges}
        </h3>
        <p className="mt-0.5 text-sm text-soft">{about}</p>
        <p className="mt-0.5 text-[0.8125rem] text-faint">
          {line} ·{" "}
          <Outside href={page} className="inline-flex items-center gap-1">
            its page <ExternalLink size={11} aria-hidden />
          </Outside>
        </p>
      </div>
      {here ? (
        <Badge tone="good" icon={Check}>
          Is there
        </Badge>
      ) : (
        <Button
          small
          kind={main ? "main" : "plain"}
          icon={Download}
          busy={busy}
          disabled={coming || held}
          onClick={async () => {
            setBusy(true);
            await get();
            setBusy(false);
          }}
        >
          {coming ? "On its way" : "Get it"}
        </Button>
      )}
    </li>
  );
}

function Pick({ p, v, coming, bring }: { p: LocalPick; v: LocalView; coming: boolean; bring: Bring }) {
  const [tone, fit, note] = fitOf(p.fit, v.machine);
  const at = useAt();
  const title = p.best && best(p.best, at.name);
  const files = [...p.files, p.eyes, p.helper].filter((f) => f !== null);
  return (
    <Offer
      title={p.name}
      badges={
        <>
          {title && (
            <Badge tone="accent" tip={title[1]}>
              {title[0]}
            </Badge>
          )}
          <Badge tone={tone} tip={note}>
            {fit}
          </Badge>
          <Abilities facts={p.facts} sees={!!p.eyes} />
        </>
      }
      about={p.about}
      line={`${size(p.size)} · remembers up to ${brief(p.facts.context)} tokens · licence ${p.licence}`}
      page={p.page}
      here={p.here}
      coming={coming}
      main={!!title}
      get={() => bring(p.name, p.repo, files)}
    />
  );
}

export function Recommended({ v, bring }: { v: LocalView; bring: Bring }) {
  const { name } = useAt();
  const list = (all: LocalPick[]) => (
    <ul>
      {all.map((p) => (
        <Pick key={p.id} p={p} v={v} bring={bring} coming={v.downloads.some((d) => d.repo === p.repo && d.state !== "failed")} />
      ))}
    </ul>
  );
  const first = v.picks.filter((p) => p.best);
  const others = v.picks.filter((p) => !p.best && p.fit !== "too_large");
  const large = v.picks.filter((p) => p.fit === "too_large");
  const more = (title: string, all: LocalPick[]): ReactNode =>
    all.length > 0 && (
      <div className="border-t border-line px-4 py-2">
        <Fold title={title} note={String(all.length)}>
          <div className="-mr-4 -ml-9">{list(all)}</div>
        </Fold>
      </div>
    );
  return (
    <section aria-label={`Models that fit ${name}`} className="flex flex-col gap-3">
      <div>
        <h2 className="text-base">Models that fit {name}</h2>
        <p className="text-sm text-soft">Chosen for its graphics and its memory. All of them are free, also for work. Get one, then click Optimize.</p>
      </div>
      <Card>
        {first.length > 0 ? list(first) : <p className="px-4 py-3 text-sm text-soft">None of the models in this list runs on {name}. Smaller ones are on Hugging Face, below.</p>}
        {more(`Others that run on ${name}`, others)}
        {more(`Too large for ${name}`, large)}
      </Card>
    </section>
  );
}

function RepoDialog({ repo, v, bring, onClose }: { repo: string; v: LocalView; bring: Bring; onClose: () => void }) {
  const { data, error, reload } = useData<RepoPage>(`${useAt().base}/repo${query({ name: repo })}`);
  const [at, setAt] = useState<number | null>(null);
  const [sees, setSees] = useState(true);
  const [helped, setHelped] = useState(false);
  const [busy, setBusy] = useState(false);
  const usual = data ? Math.max(0, data.variants.findIndex((x) => x.label === data.usual)) : 0;
  const chosen = data?.variants[at ?? usual];
  const [eyes, helper] = [smallest(data?.eyes ?? [])?.file, smallest(data?.helpers ?? [])?.file];
  const files = chosen ? [...chosen.files, ...(eyes && sees ? [eyes] : []), ...(helper && helped ? [helper] : [])] : [];
  const all = sum(files);
  // The page of a model for MLX or OpenVINO has one variant, and says in its own name which.
  const single = data?.runs && data.runs !== "llama" ? TITLES[data.runs] : undefined;
  const lacks = single && v.other?.lacks;
  const get = async () => {
    setBusy(true);
    const name = repo.split("/")[1].replace(/-GGUF$/i, "");
    if (await bring(chosen?.label && !single ? `${name} ${chosen.label}` : name, repo, files, data?.runs)) onClose();
    setBusy(false);
  };
  return (
    <Dialog
      title={repo}
      width="40rem"
      onClose={onClose}
      footer={
        <>
          {v.folder.room !== null && <span className="mr-auto text-[0.8125rem] text-faint">{size(v.folder.room)} are free on the drive</span>}
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" icon={Download} busy={busy} disabled={!chosen || data?.gated || !!lacks} onClick={get}>
            Get it{chosen && ` (${size(all)})`}
          </Button>
        </>
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <div className="flex flex-col gap-4 text-sm">
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-soft">
            <span>
              Licence: <b className="font-medium text-text">{data.licence || "not said"}</b>
            </span>
            {data.context > 0 && <span>remembers up to {brief(data.context)} tokens</span>}
            <span>{compact(data.downloads)} downloads</span>
            <Outside href={data.page} className="inline-flex items-center gap-1">
              Its page <ExternalLink size={12} aria-hidden />
            </Outside>
          </p>
          {data.gated && <Notice tone="warn">Its owner wants people to sign in at Hugging Face first, so the app cannot bring it. Others often publish the same model openly: look for its name.</Notice>}
          {lacks && <Notice tone="warn">{lacks}</Notice>}
          <fieldset className="flex flex-col gap-1.5">
            <legend className="mb-1 text-[0.8125rem] font-medium">{single ? `This one runs with ${single}. Other sizes of it have pages of their own.` : "Which one? The smaller, the less exact."}</legend>
            {data.variants.map((x, i) => {
              const [tone, fit, note] = fitOf(x.fit, v.machine, data.runs);
              const on = i === (at ?? usual);
              return (
                <label key={x.files[0]?.path ?? i} className={cx("flex items-center gap-3 rounded-lg border px-3 py-2 transition-colors", on ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
                  <input type="radio" name="variant" className="accent-accent" checked={on} onChange={() => setAt(i)} />
                  <span className="min-w-0 flex-1 truncate font-medium">{x.label || x.files[0]?.path}</span>
                  {i === usual && !single && <Badge tip="A good balance of size and exactness, and what most people take">usual</Badge>}
                  <Badge tone={tone} tip={note}>
                    {fit}
                  </Badge>
                  <span className="w-20 text-right text-soft tabular-nums">{size(x.size)}</span>
                </label>
              );
            })}
          </fieldset>
          {eyes && <Switch on={sees} onChange={setSees} label={`It can see pictures (${size(eyes.size)} more)`} />}
          {helper && <Switch on={helped} onChange={setHelped} label={`A small model that helps it to be faster (${size(helper.size)} more)`} note="Optimize tries out whether it really does." />}
          <p className="text-[0.8125rem] text-faint">What a page says about a model comes from whoever put it there. Take models from people you know, and read the licence before you use one for work.</p>
        </div>
      )}
    </Dialog>
  );
}

export function Find({ v, bring }: { v: LocalView; bring: Bring }) {
  const at = useAt();
  const [text, setText] = useState("");
  const [asked, setAsked] = useState<string | null>(null);
  const [repo, setRepo] = useState<string | null>(null);
  const [runs, setRuns] = useState<Runs>("llama");
  const { data, error, reload } = useData<FoundRepo[]>(asked === null ? null : `${at.base}/search${query({ q: asked, runs: runs === "llama" ? undefined : runs })}`);
  const look = () => {
    const named = repoOf(text);
    if (named) setRepo(named);
    else setAsked(text.trim());
  };
  return (
    <section aria-label="Every other model" className="flex flex-col gap-3">
      <div>
        <h2 className="text-base">Every other model</h2>
        <p className="text-sm text-soft">
          From <Outside href={`https://huggingface.co/models?library=${runs === "llama" ? "gguf" : runs}`}>Hugging Face</Outside>, where makers publish them. The model comes to {at.name} and runs there, not on their computers.
        </p>
      </div>
      <form
        className="flex flex-wrap gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          look();
        }}
      >
        <Search value={text} onChange={setText} placeholder="A name, or the address of a model" className="w-96 max-w-full" />
        {v.other && !v.other.lacks && (
          <Segments<Runs>
            label="For which program"
            value={runs}
            onPick={setRuns}
            options={[
              ["llama", "For llama.cpp"],
              [v.other.runs, `For ${TITLES[v.other.runs]}`],
            ]}
          />
        )}
        <Button type="submit">{text.trim() ? "Search" : "Show popular ones"}</Button>
      </form>
      {asked !== null && (
        <Card>
          {error && <Trouble error={error} retry={reload} />}
          {!data && !error && <Loading />}
          {data && !data.length && <p className="px-4 py-6 text-center text-sm text-faint">Nothing was found that runs with {TITLES[runs]}.</p>}
          <ul>
            {data?.map((f) => (
              <li key={f.repo} className="border-b border-line last:border-0">
                <button type="button" onClick={() => setRepo(f.repo)} className="flex w-full flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5 text-left text-sm hover:bg-sunken/60">
                  <span className="min-w-64 flex-1">
                    <span className="flex flex-wrap items-center gap-2 font-medium">
                      <span className="wrap-anywhere">{f.repo}</span>
                      <Abilities facts={{ tools: f.tools, thinks: false }} sees={f.pictures} />
                      {f.gated && <Badge tone="warn">wants a sign-in</Badge>}
                    </span>
                    <span className="block text-[0.8125rem] text-faint">
                      {[f.licence ? `licence ${f.licence}` : "licence not said", f.context > 0 && `up to ${brief(f.context)} tokens`, dayOf(f.updated) && `changed ${dayOf(f.updated)}`].filter(Boolean).join(" · ")}
                    </span>
                  </span>
                  <span className="text-[0.8125rem] text-faint tabular-nums">{compact(f.downloads)} downloads</span>
                </button>
              </li>
            ))}
          </ul>
        </Card>
      )}
      {repo && <RepoDialog key={repo} repo={repo} v={v} bring={bring} onClose={() => setRepo(null)} />}
    </section>
  );
}
