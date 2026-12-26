import { AppWindow, ArrowDown, Clapperboard, FlaskConical, FolderOpen, MoreHorizontal, PanelLeftOpen, PanelRight, Scale, Users } from "lucide-react";
import { type ReactNode, Suspense, lazy, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { patch, post } from "../../lib/api";
import { load, useData } from "../../lib/data";
import { drafts } from "../../lib/drafts";
import { behind } from "../../lib/live";
import { planOf } from "../../lib/plan";
import { go, usePlace } from "../../lib/route";
import { useSmall } from "../../lib/screen";
import { rememberUi, useModels, useProjects } from "../../lib/state";
import type { Mode, OpenConversation, Run, RunOptions, State } from "../../lib/types";
import { enter, quiet, quit, readAlong, readsAloud, useVoice, wakeReader } from "../../lib/voice";
import { canResume, isActive } from "../../lib/words";
import { Button, IconButton, Link, Loading, Menu, Notice, Pop, Trouble, attempt, cx, toast } from "../../ui";
import { Rotor } from "../../ui/rotor";
import { Rights, RightsNote } from "./admin";
import { Composer } from "./composer";
import { WhichOne } from "./errand";
import { Inspector } from "./inspector";
import { ConversationList, conversationItems } from "./list";
import { LiveView, memoryOf } from "./live";
import { ModePicker, ModelPicker, ProjectPicker } from "./pickers";
import { PlanBar } from "./plan";
import { AtHome, Room } from "./room";
import { Turn, turnsOf } from "./turn";
import { Microphone } from "./voice";

const Editor = lazy(() => import("../film/editor"));

const IDEAS: { icon: typeof Users; title: string; text: string; mode: Mode }[] = [
  { icon: FlaskConical, title: "Understand something", text: "Explain how a wind turbine turns moving air into electricity, step by step.", mode: "smart" },
  { icon: FolderOpen, title: "Work in a project", text: "Look at this project and tell me what it does and how it is built.", mode: "coding" },
  { icon: Scale, title: "Weigh several opinions", text: "SQLite or PostgreSQL for a small web app with one server? Give reasons.", mode: "consensus" },
  { icon: Users, title: "Give a team a big job", text: "Write a short guide to backups for a small company: research, outline, text, check.", mode: "deep-work" },
];

function Welcome({ state, onPick }: { state: State; onPick: (text: string, mode: Mode) => void }) {
  return (
    <div className="mx-auto flex w-full max-w-2xl flex-col items-center gap-6 px-4 pt-[7vh] pb-6 sm:px-6 sm:pt-[14vh]">
      <Rotor size={52} />
      <div className="text-center">
        <h1 className="text-2xl">What would you like to do?</h1>
        <p className="mt-1.5 text-sm text-soft">{state.ready > 0 ? `${state.ready} free models are ready.` : state.brand.tagline}</p>
      </div>
      <div className="grid w-full gap-2.5 sm:grid-cols-2">
        {IDEAS.map((i) => (
          <button key={i.title} type="button" onClick={() => onPick(i.text, i.mode)} className="flex items-start gap-3 rounded-xl border border-line bg-panel p-3.5 text-left shadow-card transition-colors hover:border-accent">
            <i.icon size={18} strokeWidth={1.7} aria-hidden className="mt-0.5 shrink-0 text-accent" />
            <span>
              <span className="block text-sm font-medium">{i.title}</span>
              <span className="mt-0.5 block text-[0.8125rem] text-soft">{i.text}</span>
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}

/** What one can write beside a video. */
const CUTS = ["Cut the silences and the ums", "Make a 30-second vertical clip from the best part", "Add Malay and English subtitles"];
function FilmIdeas({ onPick }: { onPick: (text: string) => void }) {
  return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-3 pt-[8vh] text-center">
      <Clapperboard size={28} strokeWidth={1.5} aria-hidden className="text-faint" />
      <h2 className="text-lg">Say what is to happen with your video</h2>
      <p className="text-sm text-soft">The AI reads what is said in it and looks at a few pictures of each scene. You can also cut by hand. Your own file is never changed, and everything can be undone.</p>
      <div className="flex flex-wrap justify-center gap-2">
        {CUTS.map((text) => (
          <Button key={text} small className="h-auto! min-h-7 shrink! py-1 whitespace-normal!" onClick={() => onPick(text)}>
            {text}
          </Button>
        ))}
      </div>
    </div>
  );
}

function PracticeNote({ state }: { state: State }): ReactNode {
  if (state.ready > 0) return null;
  if (state.practice)
    return (
      <Notice
        action={
          <span className="flex shrink-0 flex-col font-medium">
            <Link to="/providers">Connect one for free</Link>
            <Link to="/pcs">Run one on this computer</Link>
            <Link to="/pcs/help">Help another PC of mine</Link>
            <Link to="/by-hand">Ask a website by hand</Link>
          </span>
        }
      >
        Practice mode: simple rules answer, not a language model. Real models need a free account at one of the providers, or they run on this computer.
      </Notice>
    );
  return (
    <Notice tone="warn" action={<Link to="/providers" className="shrink-0 font-medium">Providers</Link>}>
      {state.accounts ? "None of your accounts has a free model ready right now." : "No provider is connected yet, so nobody can answer."} You can also <Link to="/by-hand">ask a website by hand</Link>.
    </Notice>
  );
}

/** What stands right of the chat: how an answer was made, the page of the project, or a video. One of them at a time. */
type Beside = "made" | "live" | "film" | null;

export function Chat({ state }: { state: State }) {
  const place = usePlace();
  const id = place.parts[1] ?? null;
  const at = Number(place.query.get("at")) || null;
  const look = state.settings.look;
  const ui = state.ui as { list?: boolean; inspector?: boolean; project?: string };
  // On a small screen each of these covers the chat, so it begins without them. What is open there says nothing about the PC.
  const small = useSmall();
  const usual = (): [boolean, Beside] => (small ? [false, null] : [ui.list ?? true, memoryOf(state).open ? "live" : ui.inspector ? "made" : null]);
  const [showList, setShowList] = useState(() => usual()[0]);
  const [beside, setBeside] = useState<Beside>(() => usual()[1]);
  useEffect(() => {
    // A phone that is turned has more room, or less.
    const [l, b] = usual();
    setShowList(l);
    setBeside(b);
  }, [small]);
  const [filter, setFilter] = useState(ui.project ?? "all");
  const projects = useProjects().data;

  const [open1, setOpen1] = useState<string | null>(null);
  const { data, error, reload } = useData<OpenConversation>(id ? `/conversations/${id}` : null, "conversations", "runs", "notes", "media", "films", `run:${open1}`);
  const open = id ? data : undefined;
  const run = open?.runs.find((r) => isActive(r.status));
  // Follows the run that is at work, so that the list of messages is read again whenever one of them is stored.
  useEffect(() => setOpen1(run?.id ?? null), [run?.id]);

  const [mode, setMode] = useState<Mode>(look.start_mode);
  const [route, setRoute] = useState<string | null>(null);
  const [project, setProject] = useState<string | null>(null);
  const box = id ?? "new";
  const voice = useVoice().data;
  // What is said belongs to the chat that is open, and only its answers are read aloud.
  useLayoutEffect(() => enter(box), [box]);
  const closed = behind.use();
  useEffect(() => {
    const silence = () => {
      quit();
      quiet();
    };
    // The window was closed, and the app goes on beside the clock.
    if (closed) silence();
    return silence;
  }, [closed]);
  const [inspected, setInspected] = useState<string | null>(null);
  const conversation = open?.conversation;
  // A chat with a video shows it, and so does one in which the AI has just opened one.
  const film = open?.film ?? null;
  useEffect(() => {
    if (film) setBeside("film");
    else if (open || !id) setBeside((old) => (old === "film" ? usual()[1] : old));
  }, [film, id, !!open]);
  useEffect(() => {
    setInspected(null);
    if (id) return;
    setMode(look.start_mode);
    setRoute(place.query.get("model"));
    setProject(place.query.get("project") || (filter !== "all" && filter !== "none" ? filter : null));
  }, [id, place.query.get("project"), place.query.get("model")]);
  useEffect(() => {
    if (!conversation) return;
    setMode(conversation.mode);
    setRoute(conversation.route_id);
    setProject(conversation.project_id);
  }, [conversation?.id, conversation?.mode, conversation?.route_id, conversation?.project_id]);

  const turns = useMemo(() => (open ? turnsOf(open) : []), [open]);
  const latest = turns.at(-1)?.run;
  const models = useModels().data;
  const pickRoute = async (r: string | null) => {
    const old = route;
    setRoute(r);
    if (!id) return;
    const keep = () => patch(`/conversations/${id}`, { route_id: r ?? "" });
    // Work that is under way changes hands between two steps. It is looked at first whether the new one can take it.
    const over = () => post(`/runs/${latest!.id}/model`, { route_id: r });
    if (latest && isActive(latest.status)) {
      const done = await attempt(() => over().then(() => true));
      if (done) toast(r ? `${models?.find((m) => m.id === r)?.name ?? "It"} takes over at the next step.` : "The app picks a model at the next step.");
      else setRoute(old);
    } else if (latest && canResume(latest.status)) await attempt(() => over().catch(keep));
    else await attempt(keep);
  };
  const pickProject = (p: string | null) => {
    setProject(p);
    if (id) void attempt(() => patch(`/conversations/${id}`, { project_id: p ?? "" }));
  };
  const pickMode = (m: Mode) => {
    setMode(m);
    if (id) void attempt(() => patch(`/conversations/${id}`, { mode: m }));
  };

  /** Asks, and reads the answer aloud if that is wanted. */
  const ask = async (path: string, question: object) => {
    quiet();
    const reads = readsAloud(state.settings.voice, voice) ? voice : null;
    if (reads) wakeReader(reads);
    const made = await attempt(() => post<Run>(path, question));
    if (reads && made?.conversation_id) readAlong(made.id, made.conversation_id, reads);
    return made?.conversation_id ?? null;
  };
  // An answer that was copied on a website lands in the usual box all too easily.
  const errand = open?.errand ?? null;
  const [which, setWhich] = useState<{ decide: (what: "answer" | "question" | null) => void } | null>(null);
  const send = async (text: string, files: string[]) => {
    if (errand && text.trim() && !files.length) {
      const what = await new Promise<"answer" | "question" | null>((decide) => setWhich({ decide }));
      setWhich(null);
      if (!what) return null;
      if (what === "answer") return (await attempt(() => post(`/errands/${errand.id}/answer`, { text }).then(() => true))) ? id : null;
    }
    const to = await ask("/ask", { conversation_id: id, project_id: project ?? "", text, files, mode, options: { route_id: route } });
    if (!to) return null;
    stick.current = true;
    setInspected(null);
    await load(`/conversations/${to}`);
    if (!id) {
      enter(to, box);
      go(`/chat/${to}`);
    }
    return to;
  };
  // A turn is drawn again only when it changes, so what it gets must not be new each time.
  const asking = useRef(ask);
  asking.current = ask;
  const again = useCallback(
    async (n: number, text = "", options: RunOptions = {}, putBack = false) => {
      if (!id) return;
      stick.current = true;
      setInspected(null);
      await asking.current(`/conversations/${id}/again`, { n, text, mode, options, put_back: putBack });
      await reload();
    },
    [id, mode, reload],
  );
  const inspecting = useRef<string | null>(null);
  const inspect = useCallback((r: string) => {
    setInspected(r);
    setBeside(inspecting.current === r ? null : "made");
  }, []);

  // The page follows the answer while it is written, unless the reader has scrolled up to read something.
  const scroller = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const top = useRef(0);
  const [away, setAway] = useState(false);
  const toEnd = () => {
    const s = scroller.current;
    if (s) s.scrollTop = s.scrollHeight;
  };
  const atEnd = (s: HTMLElement) => s.scrollHeight - s.scrollTop - s.clientHeight < 60;
  const scrolled = (s: HTMLElement) => {
    // Only going up stops it. The page can have grown since it last went to its end, and that is no wish to stay behind.
    if (atEnd(s)) stick.current = true;
    else if (s.scrollTop < top.current) stick.current = false;
    top.current = s.scrollTop;
    setAway(!stick.current);
  };
  useLayoutEffect(() => {
    stick.current = !at;
    if (!id) scroller.current?.scrollTo(0, 0);
    else if (!at) toEnd();
  }, [id, !!open]);
  useEffect(() => {
    const s = scroller.current;
    if (!inner.current || !s) return;
    const watch = new ResizeObserver(() => (stick.current ? toEnd() : setAway(!atEnd(s))));
    watch.observe(inner.current);
    // A longer question below leaves less room above it.
    watch.observe(s);
    return () => watch.disconnect();
  }, [id, !!open]);
  useEffect(() => {
    if (!at || !open) return;
    const turn = [...document.querySelectorAll<HTMLElement>("[data-n]")].findLast((e) => Number(e.dataset.n) <= at);
    turn?.scrollIntoView({ block: "center" });
  }, [at, !!open]);

  const lastRun = latest?.id ?? null;
  const plan = useMemo(() => planOf(turns.at(-1)?.replies ?? []), [turns]);
  // As long as something is left to do. Afterwards it stands among the steps.
  const planned = plan.length > 1 && !!latest && (isActive(latest.status) || (canResume(latest.status) && latest.status !== "FAILED"));
  inspecting.current = beside === "made" ? (inspected ?? lastRun) : null;
  const busy = !!run;
  const waiting = state.approvals.filter((a) => a.conversation_id === id && id);
  const now = projects?.find((p) => p.id === project);
  const hint = busy ? "You can already write the next question" : errand ? "Paste the answer above, or ask something new" : mode === "deep-work" ? "Describe the job for the team" : mode === "coding" && !project ? "Choose a project below, then say what to do" : "Ask anything";
  const list = (on: boolean) => {
    setShowList(on);
    if (!small) void rememberUi({ list: on });
  };
  const put = (what: Beside) => {
    setBeside(what);
    if (!small) void rememberUi({ inspector: what === "made", live: { open: what === "live" } });
  };
  const live = beside === "live";
  const cuts = beside === "film" && !!film;
  /** It needs so much room that the list of chats goes when the window is small. */
  const large = live || cuts;
  // An agent of this chat has a page open.
  const watched = !!id && state.live.includes(id);
  return (
    <div className="relative flex min-w-0 flex-1">
      {showList && (
        // In a small window there is no room for three. On a phone it closes when a chat was chosen.
        <div className={cx("contents", large && "max-lg:hidden")} onClick={(e) => small && (e.target as Element).closest("a") && setShowList(false)}>
          <ConversationList
            id={id}
            project={filter}
            onProject={(p) => {
              setFilter(p);
              void rememberUi({ project: p });
            }}
            onHide={() => list(false)}
          />
        </div>
      )}
      <main className={cx("relative flex flex-1 flex-col", large ? "min-w-0 sm:min-w-88" : "min-w-0")}>
        <header className="flex h-12 shrink-0 items-center gap-1.5 border-b border-line px-3">
          {(!showList || large) && (
            <IconButton
              small
              icon={PanelLeftOpen}
              label="Show the conversations"
              className={showList ? "lg:hidden" : ""}
              onClick={() => {
                list(true);
                if (large && innerWidth < 1024) put(null);
              }}
            />
          )}
          <h1 className="min-w-0 truncate px-1.5 text-[0.95rem]">{conversation?.title ?? "New conversation"}</h1>
          {now && (
            <Link to={`/projects/${now.id}`} className="flex max-w-2/5 shrink-0 items-center gap-1.5 rounded-md bg-sunken px-2 py-0.5 text-[0.8rem] text-soft no-underline hover:text-text max-sm:hidden">
              <FolderOpen size={13} aria-hidden className="shrink-0" /> <span className="truncate">{now.name}</span>
            </Link>
          )}
          <span className="flex-1" />
          {id && <Rights state={state} id={id} project={now} />}
          {conversation && (
            <Pop role="menu" align="end" label="Conversation" trigger={(p) => <IconButton small icon={MoreHorizontal} label="More" {...p} />}>
              {(close) => <Menu close={close} items={conversationItems(conversation, true)} />}
            </Pop>
          )}
          {film && <IconButton small icon={Clapperboard} label={cuts ? "Hide the video" : "Show the video"} on={cuts} onClick={() => setBeside(cuts ? null : "film")} />}
          <span className="relative flex">
            <IconButton small icon={AppWindow} label={live ? "Hide the live view" : watched ? "An agent has a page open. Show the live view." : "Show the live view"} on={live} onClick={() => put(live ? null : "live")} />
            {watched && !live && <span aria-hidden className="pointer-events-none absolute top-0.5 right-0.5 size-2 rounded-full bg-accent ring-2 ring-bg" />}
          </span>
          <IconButton small icon={PanelRight} label={beside === "made" ? "Hide how it was made" : "Show how it was made"} on={beside === "made"} onClick={() => put(beside === "made" ? null : "made")} />
        </header>
        <div
          ref={scroller}
          className="min-h-0 flex-1 overflow-y-auto"
          onScroll={(e) => scrolled(e.currentTarget)}
          onClickCapture={(e) => {
            // Whoever opens something wants to read it, so it stays where it is.
            if ((e.target as Element).closest("[aria-expanded=false]")) stick.current = false;
          }}
        >
          {!id ? (
            <Welcome
              state={state}
              onPick={(text, m) => {
                setMode(m);
                drafts.begin(box, text);
              }}
            />
          ) : (
            <div ref={inner} className="mx-auto flex max-w-3xl flex-col gap-8 px-4 pt-6 pb-8 in-data-[density=compact]:gap-5 sm:px-6">
              {error && <Trouble error={error} retry={reload} />}
              {!open && !error && <Loading />}
              {film && open && !turns.length && <FilmIdeas onPick={(text) => drafts.begin(box, text)} />}
              {turns.map((t, i) => (
                <Turn
                  key={t.key}
                  turn={t}
                  conversation={open!.conversation}
                  steps={open!.steps}
                  approvals={i === turns.length - 1 ? waiting : NONE}
                  errand={errand && errand.run_id === t.run?.id && i === turns.length - 1 ? errand : null}
                  webChats={open!.web_chats}
                  last={i === turns.length - 1}
                  marked={!!at && (t.user?.n ?? 0) <= at && (turns[i + 1]?.user?.n ?? Infinity) > at}
                  showThinking={look.show_thinking}
                  inspected={!!t.run && inspecting.current === t.run.id}
                  onInspect={inspect}
                  onAgain={again}
                />
              ))}
            </div>
          )}
        </div>
        <div className="relative mx-auto w-full max-w-3xl px-6 pb-4 max-sm:px-2.5 max-sm:pb-2">
          {away && id && (
            <Button
              small
              icon={ArrowDown}
              className="absolute -top-10 left-1/2 -translate-x-1/2 rounded-full! shadow-card"
              onClick={() => {
                stick.current = true;
                toEnd();
              }}
            >
              To the end
            </Button>
          )}
          <div className={cx("mb-2 flex flex-col gap-2 empty:hidden")}>
            <PracticeNote state={state} />
            {id && <RightsNote state={state} id={id} />}
            {planned && <PlanBar steps={plan} busy={busy} />}
          </div>
          <Composer
            key={box}
            place={box}
            project={project}
            busy={busy}
            look={look}
            hint={hint}
            onSend={send}
            onStop={() => {
              quiet();
              if (run) void attempt(() => post(`/runs/${run.id}/cancel`));
            }}
            beside={
              <>
                {open && <Room messages={open.messages} route={mode === "consensus" ? null : route} fill={state.settings.context.fill} />}
                <Microphone state={state} place={box} />
              </>
            }
          >
            <ModePicker mode={mode} onPick={pickMode} />
            {mode === "consensus" ? (
              <span className="px-2 text-[0.8125rem] text-faint" data-tip="Consensus always asks different models." tabIndex={0}>
                Several models
              </span>
            ) : (
              <ModelPicker route={route} onPick={pickRoute} byHand={mode === "deep-work" ? "Not in Deep Work: a team of agents needs the tools of the app." : true} />
            )}
            <ProjectPicker brief project={project} onPick={pickProject} />
            {conversation && <AtHome c={conversation} />}
          </Composer>
        </div>
      </main>
      {which && errand && <WhichOne e={errand} onAnswer={() => which.decide("answer")} onQuestion={() => which.decide("question")} onClose={() => which.decide(null)} />}
      {beside === "made" && <Inspector run={inspected ?? lastRun} onHide={() => put(null)} />}
      {cuts && (
        <Suspense fallback={<Loading />}>
          <Editor key={film} film={film} state={state} onHide={() => setBeside(null)} />
        </Suspense>
      )}
      {live && (
        <LiveView
          state={state}
          ready={!id || !!conversation}
          conversation={id}
          project={id ? (conversation?.project_id ?? null) : project}
          onPoint={(what) => {
            drafts.point(box, what);
            if (small) setBeside(null);
          }}
          onHide={() => put(null)}
        />
      )}
    </div>
  );
}
const NONE: never[] = [];
