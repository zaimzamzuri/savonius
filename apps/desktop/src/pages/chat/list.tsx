import { Archive, ArchiveRestore, Download, MoreHorizontal, PanelLeftClose, Pencil, Pin, PinOff, Search as Glass, ShieldAlert, SquarePen, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { get, patch, remove, save } from "../../lib/api";
import { useData } from "../../lib/data";
import { era, plural } from "../../lib/format";
import { go } from "../../lib/route";
import { useAppState, useProjects } from "../../lib/state";
import { CTRL } from "../../lib/system";
import type { Conversation, OpenConversation } from "../../lib/types";
import { isActive, runWord } from "../../lib/words";
import { ALSO, Dot, IconButton, Link, Menu, Pop, Select, Trouble, ask, attempt, cx } from "../../ui";

export function conversationItems(c: Conversation, open: boolean) {
  const change = (what: Partial<Conversation>) => attempt(() => patch(`/conversations/${c.id}`, what));
  return [
    {
      label: "Rename",
      icon: Pencil,
      pick: async () => {
        const title = await ask({ title: "Rename the conversation", field: "Name", value: c.title, yes: "Rename" });
        if (title) await change({ title });
      },
    },
    { label: c.pinned ? "Unpin" : "Pin to the top", icon: c.pinned ? PinOff : Pin, pick: () => change({ pinned: !c.pinned }) },
    { label: "Save as a text file", icon: Download, pick: () => attempt(() => save(`/conversations/${c.id}/export`, `${c.title}.md`)) },
    { label: c.archived ? "Take out of the archive" : "Archive", icon: c.archived ? ArchiveRestore : Archive, pick: () => change({ archived: !c.archived }) },
    {
      label: "Delete",
      icon: Trash2,
      bad: true,
      pick: async () => {
        const here = await get<OpenConversation>(`/conversations/${c.id}?limit=1`).catch(() => null);
        const notes = here?.learned.filter((n) => n.source !== "you").length ?? 0;
        const also = notes > 0 ? `Also forget the ${plural(notes, "note")} from it` : undefined;
        const stays = `${here?.web_chats.length ? " Chats that you had about it on websites stay there." : ""}${notes > 0 ? " What the app has noted for later chats stays, unless you say otherwise." : ""}`;
        const yes = await ask({ title: "Delete this conversation?", text: `Its messages, files and runs are deleted for good.${stays}`, yes: "Delete", bad: true, also });
        if (yes === null) return;
        if ((await attempt(() => remove(`/conversations/${c.id}${yes === ALSO ? "?notes=true" : ""}`).then(() => true))) && open) go("/chat", true);
      },
    },
  ];
}

export function ConversationList({ id, project, onProject, onHide }: { id: string | null; project: string; onProject: (p: string) => void; onHide: () => void }) {
  const [archived, setArchived] = useState(false);
  const projects = useProjects().data ?? [];
  const rights = useAppState().data?.admin.on;
  const path = `/conversations?limit=300${archived ? "&archived=true" : ""}${project === "all" ? "" : `&project=${encodeURIComponent(project === "none" ? "" : project)}`}`;
  const { data, error, reload } = useData<Conversation[]>(path, "conversations", "runs");
  const groups = useMemo(() => {
    const all = data ?? [];
    const pinned = all.filter((c) => c.pinned);
    const rest = Object.groupBy(all.filter((c) => !c.pinned), (c) => era(c.updated_at));
    return [...(pinned.length ? [["Pinned", pinned] as const] : []), ...(Object.entries(rest) as [string, Conversation[]][])];
  }, [data]);
  const options: [string, string][] = [["all", "All conversations"], ["none", "Without a project"], ...projects.filter((p) => !p.archived).map((p) => [p.id, p.name] as [string, string])];
  return (
    <aside aria-label="Conversations" className="flex w-68 shrink-0 flex-col border-r border-line max-sm:absolute max-sm:inset-0 max-sm:z-20 max-sm:w-auto max-sm:border-r-0 max-sm:bg-bg">
      <div className="flex items-center gap-1 px-2.5 pt-2.5 pb-1.5">
        <Link to={project !== "all" && project !== "none" ? `/chat?project=${project}` : "/chat"} className="flex h-8 flex-1 items-center gap-2 rounded-lg bg-accent px-3 text-sm font-medium text-on no-underline hover:brightness-110">
          <SquarePen size={15} aria-hidden />
          New conversation
        </Link>
        <IconButton small icon={Glass} label={`Search (${CTRL}+K)`} onClick={() => dispatchEvent(new Event("palette"))} />
        <IconButton small icon={PanelLeftClose} label="Hide the list" onClick={onHide} />
      </div>
      <div className="px-2.5 pb-1.5">
        <Select aria-label="Show" className="h-8 border-transparent bg-transparent py-0 text-[0.8125rem] text-soft" value={project} options={options} onPick={onProject} />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
        {error && <Trouble error={error} retry={reload} />}
        {groups.map(([name, all]) => (
          <section key={name} aria-label={name}>
            <h2 className="px-2 pt-3 pb-1 font-sans text-[0.75rem] font-medium tracking-normal text-faint">{name}</h2>
            <ul>
              {all.map((c) => {
                const open = c.id === id;
                const word = c.run_status ? runWord(c.run_status) : null;
                return (
                  <li key={c.id} className={cx("group relative rounded-lg", open ? "bg-sunken" : "hover:bg-sunken/60")}>
                    <Link to={`/chat/${c.id}`} aria-current={open ? "true" : undefined} className={cx("flex items-center gap-2 px-2 py-1.5 pr-8 text-sm text-text no-underline in-data-[density=compact]:py-1", open && "font-medium")}>
                      <span className="min-w-0 flex-1 truncate">{c.title}</span>
                      {rights?.some((r) => r.conversation_id === c.id) && <ShieldAlert size={14} role="img" aria-label="Administrator rights are on" className="shrink-0 text-warn" />}
                      {word && <Dot tone={word[1]} pulse={isActive(c.run_status)} label={word[0]} />}
                    </Link>
                    <div className="absolute top-1/2 right-1 -translate-y-1/2 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 has-aria-expanded:opacity-100 touch:opacity-100">
                      <Pop role="menu" align="end" label="Conversation" trigger={(p) => <IconButton small icon={MoreHorizontal} label={`More for ${c.title}`} className="hover:bg-raised" {...p} data-tip={undefined} />}>
                        {(close) => <Menu close={close} items={conversationItems(c, open)} />}
                      </Pop>
                    </div>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
        {data && !data.length && <p className="px-2 py-8 text-center text-sm text-faint">{archived ? "The archive is empty." : "Your conversations will be listed here."}</p>}
      </div>
      <button type="button" onClick={() => setArchived(!archived)} className="border-t border-line px-4 py-2 text-left text-[0.8125rem] text-soft hover:bg-sunken hover:text-text">
        {archived ? "Back to the open conversations" : "Archive"}
      </button>
    </aside>
  );
}
