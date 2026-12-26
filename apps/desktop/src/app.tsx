import {
  Activity, Bot, Boxes, Brain as BrainSign, CircleArrowUp, Clapperboard, ClipboardPaste, Cpu, Ellipsis, FlaskConical, FolderOpen, Gauge, Images, type LucideIcon, MessageSquare, Plug, RotateCcw, Settings as Cog, SlidersHorizontal, Smartphone, Wrench,
} from "lucide-react";
import { type ReactNode, Suspense, lazy, useEffect, useState } from "react";
import { Approvals, Asked } from "./approvals";
import { Enter } from "./enter";
import { Leaving } from "./leaving";
import { Palette } from "./palette";
import { far } from "./lib/api";
import { moment } from "./lib/format";
import { connection, returning } from "./lib/live";
import { useAppState } from "./lib/state";
import { go, usePlace } from "./lib/route";
import type { State } from "./lib/types";
import { UpdateBar, useUpdate } from "./update";
import { AskHost, Button, Dialog, Empty, Link, Loading, Menu, Pop, TipHost, ToastHost, Trouble, cx, toast } from "./ui";
import { Rotor } from "./ui/rotor";
import { Safe } from "./ui/safe";
import { Chat } from "./pages/chat";
import { SetUp } from "./pages/chat/voice";

const Projects = lazy(() => import("./pages/projects"));
const Runs = lazy(() => import("./pages/runs"));
const Media = lazy(() => import("./pages/media"));
const Films = lazy(() => import("./pages/film"));
const Brain = lazy(() => import("./pages/brain"));
const Models = lazy(() => import("./pages/models"));
const Providers = lazy(() => import("./pages/providers"));
const ByHand = lazy(() => import("./pages/by-hand"));
const Pcs = lazy(() => import("./pages/pcs"));
const Away = lazy(() => import("./pages/away"));
const Tools = lazy(() => import("./pages/tools"));
const Playground = lazy(() => import("./pages/playground"));
const Benchmarks = lazy(() => import("./pages/benchmarks"));
const UsagePage = lazy(() => import("./pages/usage"));
const SettingsPage = lazy(() => import("./pages/settings"));

export const PAGES: { id: string; name: string; icon: LucideIcon }[] = [
  { id: "chat", name: "Chat", icon: MessageSquare },
  { id: "projects", name: "Projects", icon: FolderOpen },
  { id: "runs", name: "Agent runs", icon: Bot },
  { id: "media", name: "Media", icon: Images },
  { id: "films", name: "Video editor", icon: Clapperboard },
  { id: "brain", name: "Brain", icon: BrainSign },
  { id: "models", name: "Models", icon: Boxes },
  { id: "providers", name: "Providers", icon: Plug },
  { id: "by-hand", name: "By hand", icon: ClipboardPaste },
  { id: "pcs", name: "My PCs", icon: Cpu },
  { id: "away", name: "On the go", icon: Smartphone },
  { id: "tools", name: "Tools", icon: Wrench },
  { id: "playground", name: "Playground", icon: SlidersHorizontal },
  { id: "benchmarks", name: "Benchmarks", icon: FlaskConical },
  { id: "usage", name: "Usage", icon: Gauge },
  { id: "settings", name: "Settings", icon: Cog },
];

/** The user's own look. The page already arrives with most of it. */
function useLook(state: State | undefined) {
  const look = state?.settings.look;
  useEffect(() => {
    if (!look) return;
    const root = document.documentElement;
    root.dataset.theme = look.theme;
    root.dataset.density = look.density;
    root.toggleAttribute("data-still", look.reduce_motion);
    root.style.setProperty("--size", `${look.text_size}px`);
    if (look.accent) root.style.setProperty("--own", look.accent);
    else root.style.removeProperty("--own");
  }, [look]);
}

/** Said once after the start that brought a backup back. */
function WelcomeBack({ state }: { state: State }) {
  const back = state.brought_back;
  const start = String(state.started_at);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!back || sessionStorage.getItem("back") === start) return;
    sessionStorage.setItem("back", start);
    if (back.left_out.length) setOpen(true);
    else toast(`The backup is back. ${moment(back.made_at)}.`, "good", "What was here before is a backup now too.", 12_000);
  }, [back, start]);
  if (!back || !open) return null;
  const close = () => setOpen(false);
  return (
    <Dialog title="The backup is in" onClose={close} footer={<Button kind="main" data-first="" onClick={close}>Got it</Button>}>
      <div className="flex flex-col gap-2.5 text-sm">
        <p>The chats are here. The file was not made on this computer, so nothing that was allowed there holds here without you:</p>
        <ul className="flex list-disc flex-col gap-1 pl-4.5 text-soft marker:text-faint">
          {back.left_out.map((what) => (
            <li key={what}>{what}</li>
          ))}
        </ul>
        <p className="text-soft">What was here before is a backup now too.</p>
      </div>
    </Dialog>
  );
}

/** On the desktop the browser's menu is out of place. Text, fields, links and pictures keep it, because there it helps. */
function useQuietMenu(on: boolean | undefined) {
  useEffect(() => {
    if (!on) return;
    const quiet = (e: MouseEvent) => {
      const useful = e.target instanceof Element && e.target.closest("input, textarea, a, img");
      if (!useful && getSelection()?.isCollapsed !== false) e.preventDefault();
    };
    addEventListener("contextmenu", quiet);
    return () => removeEventListener("contextmenu", quiet);
  }, [on]);
}

const tab = (on: boolean) =>
  cx(
    "relative flex w-full flex-col items-center gap-0.5 rounded-lg py-1.5 text-center text-[0.72rem] leading-tight no-underline transition-colors in-data-[density=compact]:py-1",
    on ? "bg-tint font-medium text-accent" : "text-soft hover:bg-sunken hover:text-text",
  );

/** What waits for the user on a page: how much, and what it is. */
const waitingOn = (id: string, state: State): [number, string] =>
  id === "runs" ? [state.approvals.length, "Questions for you: "] : id === "brain" ? [state.notes_waiting, "Notes that wait for your OK: "] : id === "by-hand" ? [state.by_hand, "Texts to take to a website: "] : [0, ""];

function PageLink({ to: { id, name, icon: Glyph }, page, state, className }: { to: (typeof PAGES)[number]; page: string; state: State; className?: string }) {
  const on = page === id;
  const [waiting, what] = waitingOn(id, state);
  return (
    <Link to={`/${id}`} aria-current={on ? "page" : undefined} className={cx(tab(on), className)}>
      <Glyph size={18} strokeWidth={on ? 2.1 : 1.8} aria-hidden />
      {name}
      {waiting > 0 && (
        <span className="absolute top-0.5 right-3 grid h-4 min-w-4 place-items-center rounded-full bg-warn px-1 text-[0.65rem] font-semibold text-panel">
          <span className="sr-only">{what}</span>
          {waiting > 99 ? "99+" : waiting}
        </span>
      )}
    </Link>
  );
}

function Rail({ state, page }: { state: State; page: string }) {
  return (
    <nav aria-label="Pages" className="flex w-19 shrink-0 flex-col items-center gap-0.5 overflow-y-auto border-r border-line px-1.5 py-2.5 [scrollbar-width:none] max-sm:hidden">
      <Link to="/chat" aria-label={`${state.brand.name}: new conversation`} data-tip={state.at_work ? "At work. A click starts a new conversation." : "New conversation"} className="mb-1.5 rounded-xl p-2 text-text hover:bg-sunken">
        <Rotor size={30} turning={state.at_work > 0} />
      </Link>
      {PAGES.map((p) => (
        <PageLink key={p.id} to={p} page={page} state={state} className={p.id === "settings" ? "mt-auto" : undefined} />
      ))}
    </nav>
  );
}

/** On a phone the pages stand below, where the thumb is: the first ones, and a menu with the others. */
const FIRST = 4;
function Bar({ state, page }: { state: State; page: string }) {
  const others = PAGES.slice(FIRST);
  const on = others.some((p) => p.id === page);
  return (
    <nav aria-label="Pages" className="flex shrink-0 gap-0.5 border-t border-line px-1.5 py-1 sm:hidden">
      {PAGES.slice(0, FIRST).map((p) => (
        <PageLink key={p.id} to={p} page={page} state={state} />
      ))}
      <Pop
        role="menu"
        side="top"
        align="end"
        label="More pages"
        trigger={(p) => (
          <button type="button" className={tab(on)} {...p}>
            <Ellipsis size={18} strokeWidth={on ? 2.1 : 1.8} aria-hidden />
            More
          </button>
        )}
      >
        {(close) => <Menu close={close} items={others.map((p) => ({ label: p.name, icon: p.icon, checked: p.id === page, pick: () => go(`/${p.id}`) }))} />}
      </Pop>
    </nav>
  );
}

function Screen({ page, state }: { page: string; state: State }) {
  switch (page) {
    case "chat":
      return <Chat state={state} />;
    case "projects":
      return <Projects />;
    case "runs":
      return <Runs />;
    case "media":
      return <Media state={state} />;
    case "films":
      return <Films state={state} />;
    case "brain":
      return <Brain state={state} />;
    case "models":
      return <Models state={state} />;
    case "providers":
      return <Providers state={state} />;
    case "by-hand":
      return <ByHand state={state} />;
    // What the page was called when there was only one.
    case "this-pc":
    case "pcs":
      return <Pcs state={state} />;
    case "away":
      return <Away state={state} />;
    case "tools":
      return <Tools state={state} />;
    case "playground":
      return <Playground state={state} />;
    case "benchmarks":
      return <Benchmarks state={state} />;
    case "usage":
      return <UsagePage state={state} />;
    case "settings":
      return <SettingsPage state={state} />;
    default:
      return (
        <main className="flex-1">
          <Empty title="There is no such page" action={<Link to="/chat">Back to the chat</Link>} />
        </main>
      );
  }
}

function Middle({ children }: { children: ReactNode }) {
  return <div className="grid h-full place-items-center px-6">{children}</div>;
}

export function App() {
  const { data: state, error, reload } = useAppState();
  const line = connection.use();
  const { page, path } = usePlace();
  const [late, setLate] = useState(false);
  const away = returning.use();
  const update = useUpdate().data;
  useLook(state);
  useQuietMenu(state?.desktop);
  useEffect(() => {
    const name = PAGES.find((p) => p.id === page)?.name;
    if (state) document.title = name && page !== "chat" ? `${name} · ${state.brand.name}` : state.brand.name;
  }, [state, page]);
  useEffect(() => {
    if (line === "open") return setLate(false);
    const t = setTimeout(() => setLate(true), 1500);
    return () => clearTimeout(t);
  }, [line]);

  if (away)
    return (
      <Middle>
        <Empty icon={RotateCcw} title="Bringing the backup back">
          The app closes for a moment and starts again by itself. With years of chats this can take half a minute.
        </Empty>
      </Middle>
    );
  if (update?.step === "installing")
    return (
      <Middle>
        <Empty icon={CircleArrowUp} title={`Installing version ${update.news?.version ?? ""}`}>
          The app closes for a moment and opens again by itself. Everything you have here stays.
        </Empty>
      </Middle>
    );
  if (line === "stranger" || error?.status === 401)
    return far ? (
      <Enter />
    ) : (
      <Middle>
        <Empty icon={Plug} title="This window belongs to an earlier start">
          The app was started again and has a new address. Open it once more from the app itself or from the command line.
        </Empty>
      </Middle>
    );
  if (!state) return <Middle>{error ? <Trouble error={error} retry={reload} /> : <Loading />}</Middle>;
  return (
    <>
      <div className="flex h-full max-sm:flex-col">
        <Rail state={state} page={page} />
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          {late && line === "lost" && (
            <div role="alert" className="flex items-center justify-center gap-2 bg-warn-tint px-4 py-1.5 text-sm">
              <Activity size={15} aria-hidden className="text-warn" />
              The engine does not answer. Trying again. If this stays, start the app once more.
            </div>
          )}
          {state.problems.map((p) => (
            <div key={p} role="alert" className="flex items-center justify-center gap-3 bg-warn-tint px-4 py-1.5 text-sm">
              {p}
            </div>
          ))}
          <UpdateBar state={state} />
          <div className="flex min-h-0 flex-1">
            <Suspense fallback={<div className="flex-1"><Loading /></div>}>
              <Safe place={path}>
                <Screen page={page} state={state} />
              </Safe>
            </Suspense>
          </div>
          <Asked state={state} />
        </div>
        <Bar state={state} page={page} />
      </div>
      <Approvals state={state} />
      <Palette />
      <Leaving />
      <SetUp state={state} />
      <WelcomeBack state={state} />
      <AskHost />
      <ToastHost />
      <TipHost />
    </>
  );
}

export { Button };
