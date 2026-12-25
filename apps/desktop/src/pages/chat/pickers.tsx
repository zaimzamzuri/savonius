import { Boxes, Brain, Check, ChevronDown, ClipboardPaste, Eye, FolderOpen, Sparkles, Wrench } from "lucide-react";
import { useMemo, useState } from "react";
import { isByHand, siteOf, useByHand } from "../../lib/by-hand";
import { compact, percent, until } from "../../lib/format";
import { MODES, modeName, useModels, useProjects } from "../../lib/state";
import type { Mode, Model } from "../../lib/types";
import { Button, Link, Menu, Pop, Search, arrows, cx } from "../../ui";

const trigger = "h-7 gap-1.5 px-2 text-[0.8125rem]";

export function ModePicker({ mode, onPick }: { mode: Mode; onPick: (m: Mode) => void }) {
  return (
    <Pop
      role="menu"
      side="top"
      label="Mode"
      trigger={(p) => (
        <Button kind="quiet" small className={trigger} data-tip="How the answer is made" {...p}>
          {modeName(mode)}
          <ChevronDown size={13} aria-hidden className="max-sm:hidden" />
        </Button>
      )}
    >
      {(close) => <Menu className="w-84" close={close} items={MODES.map((m) => ({ label: m.name, note: m.about, checked: m.id === mode, pick: () => onPick(m.id) }))} />}
    </Pop>
  );
}

function Abilities({ m }: { m: Model }) {
  const window = m.caps.context_window;
  return (
    <span className="flex items-center gap-1.5 text-faint">
      {m.caps.input.includes("image") && <Eye size={13} aria-label="sees pictures" data-tip="Sees pictures" />}
      {m.caps.tools && <Wrench size={12} aria-label="uses tools" data-tip="Uses tools" />}
      {m.caps.reasoning && <Brain size={13} aria-label="thinks first" data-tip="Thinks before it answers" />}
      {window && <span className="text-[0.75rem]">{compact(window)}</span>}
    </span>
  );
}

/** Websites that the user works with by hand can be chosen too. A text says why that is not possible just now. */
type ByHandHere = true | string;
/** One model of one provider. The same model at two providers is two lines, because each has its own allowance. */
export function ModelList({ chosen, onPick, automatic = true, byHand, filter }: { chosen: string | null; onPick: (id: string | null) => void; automatic?: boolean; byHand?: ByHandHere; filter?: (m: Model) => boolean }) {
  const { data = [] } = useModels();
  const sites = useByHand(!!byHand).data?.websites.filter((w) => !w.off);
  const closed = typeof byHand === "string" ? byHand : null;
  const [text, setText] = useState("");
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const groups = useMemo(() => {
    const found = data.filter((m) => !m.costs && (!filter || filter(m)) && words.every((w) => `${m.name} ${m.upstream_id} ${m.provider}`.toLowerCase().includes(w)));
    found.sort((a, b) => Number(b.ready) - Number(a.ready) || a.name.localeCompare(b.name));
    return Object.entries(Object.groupBy(found, (m) => m.provider)) as [string, Model[]][];
  }, [data, text, filter]);
  const found = (sites ?? []).filter((w) => words.every((x) => `${w.name} ${w.maker} by hand website`.toLowerCase().includes(x)));
  return (
    <div className="flex w-92 max-w-[94vw] flex-col p-1.5" onKeyDown={arrows}>
      <div className="px-1 pb-1.5">
        <input data-first type="search" spellCheck={false} className="field h-8" placeholder="Search models" aria-label="Search models" value={text} onChange={(e) => setText(e.target.value)} />
      </div>
      {automatic && !words.length && (
        <button type="button" role="option" aria-selected={!chosen} onClick={() => onPick(null)} className="flex items-start gap-2.5 rounded-md px-2.5 py-1.5 text-left hover:bg-sunken focus:bg-sunken focus:outline-none">
          <Sparkles size={15} aria-hidden className="mt-0.5 text-accent" />
          <span className="flex-1 text-sm">
            Automatic
            <span className="block text-[0.8rem] text-faint">Picks the best free model for every question.</span>
          </span>
          {!chosen && <Check size={15} className="mt-0.5 text-accent" aria-hidden />}
        </button>
      )}
      {groups.map(([provider, models]) => (
        <div key={provider} role="group" aria-label={provider}>
          <div className="px-2.5 pt-2.5 pb-1 text-[0.75rem] font-medium text-faint">{provider}</div>
          {models.map((m) => (
            <button
              key={m.id}
              type="button"
              role="option"
              aria-selected={m.id === chosen}
              onClick={() => onPick(m.id)}
              className="flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left hover:bg-sunken focus:bg-sunken focus:outline-none"
            >
              <span className="min-w-0 flex-1">
                <span className={cx("block truncate text-sm", !m.ready && "text-faint")}>{m.name}</span>
                {!m.ready && <span className="block truncate text-[0.78rem] text-faint">{m.at ? `Back ${until(m.at)}` : m.reasons[0]}</span>}
              </span>
              <Abilities m={m} />
              {m.ready && m.left !== null && (
                <span className={cx("w-9 text-right text-[0.75rem]", m.left <= 0.1 ? "text-bad" : "text-faint")} data-tip="Left of its free allowance">
                  {percent(m.left)}
                </span>
              )}
              {m.id === chosen && <Check size={15} className="text-accent" aria-hidden />}
            </button>
          ))}
        </div>
      ))}
      {!groups.length && <p className="px-3 py-6 text-center text-sm text-faint">{words.length ? "No free model has this name." : "No free model is connected yet."}</p>}
      {found.length > 0 && (
        <div role="group" aria-label="By hand, on a website">
          <div className="px-2.5 pt-2.5 pb-1 text-[0.75rem] font-medium text-faint">By hand, on a website</div>
          <p className="px-2.5 pb-1 text-[0.78rem] text-faint">{closed ?? "You take the text there and bring the answer back."}</p>
          {found.map((w) => (
            <button
              key={w.id}
              type="button"
              role="option"
              aria-selected={w.route_id === chosen}
              disabled={!!closed}
              onClick={() => onPick(w.route_id)}
              className="flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left hover:bg-sunken focus:bg-sunken focus:outline-none disabled:text-faint disabled:hover:bg-transparent"
            >
              <span className="min-w-0 flex-1 truncate text-sm">{w.name}</span>
              <span className="truncate text-[0.75rem] text-faint">{w.good_for}</span>
              {w.route_id === chosen && <Check size={15} className="shrink-0 text-accent" aria-hidden />}
            </button>
          ))}
        </div>
      )}
      <Link to="/models" className="mt-1 border-t border-line px-2.5 pt-2 pb-1 text-[0.8125rem] no-underline hover:underline">
        All models
      </Link>
    </div>
  );
}

export function ModelPicker({ route, onPick, side = "top", wide, automatic = !wide, byHand }: { route: string | null; onPick: (id: string | null) => void; side?: "top" | "bottom"; wide?: boolean; automatic?: boolean; byHand?: ByHandHere }) {
  const none = automatic ? "Automatic" : "Choose a model";
  const { data = [] } = useModels();
  const m = data.find((x) => x.id === route);
  const site = useByHand(isByHand(route)).data?.websites.find((w) => w.route_id === route);
  const name = !route ? none : isByHand(route) ? `${site?.name ?? siteOf(route)} · by hand` : m ? `${m.name} · ${m.provider}` : "A model that is gone";
  return (
    <Pop
      side={side}
      label="Model"
      trigger={(p) => (
        <Button kind={wide ? "plain" : "quiet"} small={!wide} className={wide ? "w-full justify-between" : trigger} data-tip={wide ? undefined : "Which model answers"} {...p}>
          {!wide && (isByHand(route) ? <ClipboardPaste size={14} aria-hidden /> : route ? <Boxes size={14} aria-hidden /> : <Sparkles size={14} aria-hidden />)}
          <span className={cx("truncate", wide ? "min-w-0 flex-1 text-left" : "max-w-56 max-sm:max-w-26")}>{name}</span>
          <ChevronDown size={13} aria-hidden className={wide ? "" : "max-sm:hidden"} />
        </Button>
      )}
    >
      {(close) => (
        <ModelList
          chosen={route}
          automatic={automatic}
          byHand={byHand}
          onPick={(id) => {
            close();
            onPick(id);
          }}
        />
      )}
    </Pop>
  );
}

/** With `brief`, a sign takes the place of the words on a phone, for the line under a message that has no room for them. */
export function ProjectPicker({ project, onPick, empty = "No project", brief }: { project: string | null; onPick: (id: string | null) => void; empty?: string; brief?: boolean }) {
  const { data = [] } = useProjects();
  const [text, setText] = useState("");
  const now = data.find((p) => p.id === project);
  const open = data.filter((p) => !p.archived && p.name.toLowerCase().includes(text.toLowerCase()));
  return (
    <Pop
      role="menu"
      side="top"
      label="Project"
      trigger={(p) => (
        <Button kind="quiet" small className={trigger} data-tip={now ? now.root : "Give it the files of a folder"} {...p}>
          <FolderOpen size={14} aria-hidden />
          <span className={cx("max-w-40 truncate", brief && (now ? "max-sm:max-w-20" : "max-sm:sr-only"))}>{now?.name ?? empty}</span>
          <ChevronDown size={13} aria-hidden className={cx(brief && "max-sm:hidden")} />
        </Button>
      )}
    >
      {(close) => (
        <div className="w-72">
          {data.length > 8 && <Search className="p-1.5 pb-0" value={text} onChange={setText} placeholder="Search projects" />}
          <Menu
            close={close}
            items={[
              { label: empty, checked: !project, pick: () => onPick(null) },
              ...open.map((p) => ({ label: p.name, note: p.root, checked: p.id === project, pick: () => onPick(p.id) })),
            ]}
          />
          <Link to="/projects?new" className="block border-t border-line px-4 py-2 text-[0.8125rem] no-underline hover:underline">
            Add a folder as a project
          </Link>
        </div>
      )}
    </Pop>
  );
}
