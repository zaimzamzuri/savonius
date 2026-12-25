// How an answer was made: which model, why that one, what it used, what the agents did.

import { Download, PanelRightClose } from "lucide-react";
import type { ReactNode } from "react";
import { save } from "../../lib/api";
import { isByHand, siteOf, useByHand } from "../../lib/by-hand";
import { useData } from "../../lib/data";
import { brief, plural, size, took, until, when } from "../../lib/format";
import { useRun } from "../../lib/live";
import { Outside } from "../../lib/markdown";
import { atHome, modeName, useModels } from "../../lib/state";
import type { Level, OpenConversation, RunDetail, Why } from "../../lib/types";
import { levelText, purposeWord, runWord, sourceWord } from "../../lib/words";
import { Badge, Bar, Fold, IconButton, Link, Loading, Meter, Trouble, attempt } from "../../ui";

const Section = ({ title, children }: { title: string; children: ReactNode }) => (
  <section className="border-b border-line px-4 py-3.5 last:border-0">
    <h3 className="mb-2 text-[0.8125rem] text-soft">{title}</h3>
    {children}
  </section>
);

export const fraction = (l: Level) => (l.limit ? Math.max(0, Math.min(1, (l.remaining ?? l.limit) / l.limit)) : null);

export function Levels({ levels, home }: { levels: Level[]; home?: boolean }) {
  if (!levels.length) return <p className="text-[0.8125rem] text-faint">{home ? "None is needed: it runs on your own computer." : "No limits are known for it."}</p>;
  return (
    <ul className="flex flex-col gap-2.5">
      {levels.map((l) => (
        <li key={l.bucket_id} data-tip={`This number comes ${sourceWord[l.source] ?? l.source}.`}>
          <div className="mb-1 flex justify-between gap-3 text-[0.8125rem]">
            <span>
              {levelText(l)}
              {l.model && <span className="text-faint"> · {l.model}</span>}
            </span>
            {l.resets_at && l.used > 0 && <span className="shrink-0 text-faint">back {until(l.resets_at)}</span>}
          </div>
          {l.limit !== null && <Meter left={fraction(l)} label={levelText(l)} />}
        </li>
      ))}
    </ul>
  );
}

const PARTS = { capability: "Fits the task", quota: "Allowance left", reliability: "Reliable", speed: "Fast", context: "Room for text" } as const;

/** Why the router picked this model: the marks that counted, and what became of the others. */
export function Reason({ why }: { why: Why }) {
  return (
    <>
      <p className="mt-2 text-sm">{why.why}</p>
      <div className="mt-3 grid grid-cols-[auto_1fr_auto] items-center gap-x-3 gap-y-1.5 text-[0.8rem]">
        {(Object.entries(PARTS) as [keyof typeof PARTS, string][]).map(([k, name]) => (
          <div key={k} className="contents">
            <span className="text-soft">{name}</span>
            <span className="h-1.5 overflow-hidden rounded-full bg-sunken">
              <span className="block h-full rounded-full bg-strong" style={{ width: `${Math.max(0, Math.min(1, why.parts[k])) * 100}%` }} />
            </span>
            <span className="w-7 text-right text-faint tabular-nums">{Math.round(why.parts[k] * 100)}</span>
          </div>
        ))}
      </div>
      {why.notes.length > 0 && (
        <ul className="mt-3 flex flex-col gap-1 text-[0.8rem] text-soft">
          {why.notes.map((n, i) => (
            <li key={i} className="flex gap-2">
              <span className="flex-1">{n.text}</span>
              <span className={n.points < 0 ? "text-warn" : "text-good"}>
                {n.points > 0 ? "+" : ""}
                {Math.round(n.points * 100)}
              </span>
            </li>
          ))}
        </ul>
      )}
      <div className="mt-3 flex flex-col">
        {why.others.length > 0 && (
          <Fold title="Others that could have answered" note={String(why.others.length)}>
            <ul className="flex flex-col gap-1 text-[0.8125rem]">
              {why.others.map((o, i) => (
                <li key={i} className="flex justify-between gap-3">
                  <span className="truncate">
                    {o.name} <span className="text-faint">{o.provider}</span>
                  </span>
                  <span className="text-faint tabular-nums">{Math.round(o.score * 100)}</span>
                </li>
              ))}
            </ul>
          </Fold>
        )}
        {why.left_out_count > 0 && (
          <Fold title="Not asked" note={String(why.left_out_count)}>
            <ul className="flex flex-col gap-1.5 text-[0.8125rem]">
              {why.left_out.map((o, i) => (
                <li key={i}>
                  {o.name} <span className="text-faint">{o.provider}</span>
                  <div className="text-faint">
                    {o.why}
                    {o.at ? ` Back ${until(o.at)}.` : ""}
                  </div>
                </li>
              ))}
              {why.left_out_count > why.left_out.length && <li className="text-faint">and {why.left_out_count - why.left_out.length} more</li>}
            </ul>
          </Fold>
        )}
      </div>
    </>
  );
}

/** An answer that the user brought from a website: what is known about it, and the chats there. */
function Website({ route, conversation }: { route: string; conversation: string | null }) {
  const site = useByHand().data?.websites.find((w) => w.route_id === route);
  const chats = useData<OpenConversation>(conversation && `/conversations/${conversation}`, "conversations", "runs").data?.web_chats.filter((c) => c.website === siteOf(route)) ?? [];
  const name = site?.name ?? siteOf(route);
  return (
    <>
      <Section title="Model">
        <p className="text-[0.95rem] font-medium">{name}, by hand</p>
        <p className="mt-1 text-[0.8125rem] text-soft">You take the text there and bring the answer back. The app cannot see which model writes there, or what is left of your allowance.</p>
        <Link to="/by-hand" className="mt-1.5 inline-block text-[0.8125rem] no-underline hover:underline touch:py-2">
          About {name}
        </Link>
      </Section>
      {chats.length > 0 && (
        <Section title={`Chats at ${name}`}>
          <ul className="flex flex-col gap-2.5 text-[0.8125rem]">
            {chats.map((c, i) => (
              <li key={c.id}>
                <div className="flex justify-between gap-3">
                  <span>
                    {c.address ? <Outside href={c.address}>Chat {c.number}</Outside> : `Chat ${c.number}`} <span className="text-faint">since {when(c.created_at)}</span>
                  </span>
                  {i === chats.length - 1 && !c.closed && <span className="text-good">goes on</span>}
                </div>
                {site && (
                  <>
                    <div className="mt-0.5 text-faint">
                      about {brief(c.tokens)} of {brief(site.holds)} tokens
                    </div>
                    <Bar done={c.tokens} all={site.holds} label={`How full chat ${c.number} is`} className="mt-1" />
                  </>
                )}
                {c.why && <div className="mt-1 text-faint">{c.why}</div>}
              </li>
            ))}
          </ul>
          <p className="mt-2 text-[0.8rem] text-faint">The app counts these tokens itself. The website shows none.</p>
        </Section>
      )}
    </>
  );
}

export function Inspector({ run: id, onHide }: { run: string | null; onHide: () => void }) {
  const { data, error, reload } = useData<RunDetail>(id ? `/runs/${id}` : null, `run:${id}`);
  const live = useRun(id);
  const models = useModels().data;
  const request = data?.requests.findLast((r) => !r.task_id && r.why) ?? data?.requests.findLast((r) => r.why);
  const why = request?.why;
  const model = models?.find((m) => m.id === (request?.route_id ?? live?.main.route?.id));
  const sum = (field: "input_tokens" | "output_tokens") => data?.requests.reduce((n, r) => n + (r[field] ?? 0), 0) ?? 0;
  const unknown = data?.requests.filter((r) => r.status === "succeeded" && r.input_tokens === null).length ?? 0;
  const status = live && !live.done ? live.status : data?.run.status;
  const failed = data?.requests.filter((r) => r.status === "failed") ?? [];
  const chosen = data?.run.options.route_id;
  const website = isByHand(chosen) ? chosen : null;
  return (
    <aside aria-label="How this answer was made" className="flex w-80 shrink-0 flex-col border-l border-line bg-bg max-xl:absolute max-xl:inset-y-0 max-xl:right-0 max-xl:z-10 max-xl:shadow-pop max-sm:z-20 max-sm:w-full max-sm:border-l-0">
      <header className="flex h-12 shrink-0 items-center gap-2 border-b border-line pr-2 pl-4">
        <h2 className="flex-1 text-sm">How it was made</h2>
        <IconButton small icon={PanelRightClose} label="Hide" onClick={onHide} />
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        {!id && <p className="px-4 py-6 text-sm text-faint">Ask something. Here you will see which model answers, why that one, and what is left of its free allowance.</p>}
        {error && <Trouble error={error} retry={reload} />}
        {id && !data && !error && <Loading />}
        {data && (
          <>
            {website && <Website route={website} conversation={data.run.conversation_id} />}
            {(!website || request) && (
              <Section title={website ? "Models that helped" : "Model"}>
                {request ? (
                  <>
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[0.95rem] font-medium">{request.model}</span>
                      {request.simulated && <Badge tone="warn">practice</Badge>}
                      {model?.free && !request.simulated && <Badge tone="good">free</Badge>}
                    </div>
                    <p className="text-[0.8125rem] text-faint">{model?.provider ?? request.provider_id}</p>
                    {why && <Reason why={why} />}
                  </>
                ) : (
                  <p className="text-sm text-faint">{live?.main.route ? `${live.main.route.model} · ${live.main.route.provider}` : "No model was asked yet."}</p>
                )}
              </Section>
            )}
            {model && (
              <Section title="Left of the free allowance">
                <Levels levels={model.levels} home={atHome(model)} />
              </Section>
            )}
            {(!website || request) && (
              <Section title="Used by this answer">
                <dl className="grid grid-cols-2 gap-y-1 text-[0.8125rem] [&>dd]:text-right [&>dd]:tabular-nums [&>dt]:text-soft">
                  <dt>Requests</dt>
                  <dd>{data.requests.length}</dd>
                  <dt>Tokens read</dt>
                  <dd>{brief(sum("input_tokens"))}</dd>
                  <dt>Tokens written</dt>
                  <dd>{brief(sum("output_tokens"))}</dd>
                  {unknown > 0 && (
                    <>
                      <dt>Not reported</dt>
                      <dd>{plural(unknown, "request")}</dd>
                    </>
                  )}
                </dl>
              </Section>
            )}
            <Section title="Run">
              <dl className="grid grid-cols-2 gap-y-1 text-[0.8125rem] [&>dd]:text-right [&>dt]:text-soft">
                <dt>Status</dt>
                <dd>{status && <Badge tone={runWord(status)[1]}>{runWord(status)[0]}</Badge>}</dd>
                <dt>Mode</dt>
                <dd>{modeName(data.run.mode)}</dd>
                <dt>Started</dt>
                <dd>{when(data.run.created_at)}</dd>
                {data.run.completed_at && (
                  <>
                    <dt>Took</dt>
                    <dd>{took(data.run.completed_at - (data.run.started_at ?? data.run.created_at))}</dd>
                  </>
                )}
              </dl>
              <Link to={`/runs/${data.run.id}`} className="mt-2 inline-block text-[0.8125rem] no-underline hover:underline touch:py-2">
                Everything about this run
              </Link>
            </Section>
            {(data.requests.length > 1 || failed.length > 0) && (
              <Section title="Requests">
                <ul className="flex flex-col gap-1.5 text-[0.8125rem]">
                  {data.requests.map((r) => (
                    <li key={r.id}>
                      <div className="flex justify-between gap-3">
                        <span className="truncate">{r.model}</span>
                        <span className={r.status === "failed" ? "text-bad" : "text-faint"}>{r.status === "failed" ? "failed" : r.latency_ms ? took(r.latency_ms) : r.status}</span>
                      </div>
                      <div className="text-faint">{r.error ?? purposeWord[r.purpose] ?? r.purpose}</div>
                    </li>
                  ))}
                </ul>
              </Section>
            )}
            {data.artifacts.length > 0 && (
              <Section title="Files">
                <ul className="-mx-1.5">
                  {data.artifacts.map((a) => (
                    <li key={a.id}>
                      <button type="button" onClick={() => attempt(() => save(`/files/${a.id}`, a.name))} className="flex w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-[0.8125rem] hover:bg-sunken">
                        <Download size={13} aria-hidden className="text-faint" />
                        <span className="min-w-0 flex-1 truncate">{a.name}</span>
                        <span className="text-faint">{size(a.size)}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              </Section>
            )}
          </>
        )}
      </div>
    </aside>
  );
}
