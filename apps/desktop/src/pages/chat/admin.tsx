// Administrator rights for one chat: the shield in its header, and the line that says that they are on.

import { Shield, ShieldAlert } from "lucide-react";
import { call, far, post } from "../../lib/api";
import { time } from "../../lib/format";
import type { Project, State } from "../../lib/types";
import { Button, IconButton, Notice, Pop, attempt } from "../../ui";

const TOOL = "run_as_admin";

const rights = (state: State, id: string) => state.admin.on.find((o) => o.conversation_id === id);
const off = (id: string) => attempt(() => call("DELETE", `/admin/${id}`));

/** Whether agents of a chat in this project could use them at all. */
export const useful = (state: State, project: Project | undefined) =>
  !!project && project.permission_mode !== "READ_ONLY" && state.admin.here !== "none" && !state.settings.tools.off.includes(TOOL) && !project.settings.off.includes(TOOL);

/** What the shield says when it is opened. */
export function About({ state, id, done }: { state: State; id: string; done: () => void }) {
  const on = rights(state, id);
  const minutes = state.settings.tools.admin_minutes;
  const end = minutes ? `, after ${minutes} minutes without use,` : "";
  if (state.admin.here === "always")
    return (
      <p className="text-sm text-soft">
        The app was started as administrator, so everything that agents run here has these rights already. If you do not want that, end the app and start it in the usual way.
      </p>
    );
  return (
    <>
      <p className="text-sm text-soft">
        {on
          ? `They have been on since ${time(on.since)}. When something needs them, an agent in this chat asks you: you see the whole command first and say yes or no, every time.`
          : "Windows allows some things only with these rights, such as services, the firewall, or installing something for everybody. Switch them on, and Windows asks you once. After that an agent in this chat can ask you to run a command with them: you see the whole command first and say yes or no, every time."}
      </p>
      <p className="mt-2 text-sm text-soft">They end when you switch them off{end} and when the app closes. Other chats, teams and other programs never have them.</p>
      {!on && far && <p className="mt-2 text-sm font-medium">Windows asks on the PC itself, so somebody has to be there to say yes.</p>}
      <div className="mt-3 flex justify-end">
        {on ? (
          <Button data-first small onClick={() => void off(id).then(done)}>
            Switch off
          </Button>
        ) : (
          <Button data-first small kind="main" busy={state.admin.asks === id} onClick={() => void attempt(() => post("/admin", { conversation_id: id }), "Administrator rights are on for this chat.").then(done)}>
            {state.admin.asks === id ? "Windows is asking you" : "Switch on"}
          </Button>
        )}
      </div>
    </>
  );
}

export function Rights({ state, id, project }: { state: State; id: string; project: Project | undefined }) {
  const on = !!rights(state, id);
  if (!on && !useful(state, project)) return null;
  const loud = on || state.admin.here === "always";
  return (
    <Pop
      align="end"
      label="Administrator rights for this chat"
      className="w-88 max-w-[90vw]"
      trigger={(p) => <IconButton small icon={loud ? ShieldAlert : Shield} label={loud ? "Administrator rights are on" : "Administrator rights"} className={loud ? "text-warn" : undefined} {...p} />}
    >
      {(close) => (
        <div className="p-4">
          <h2 className="mb-1.5 text-[0.95rem]">Administrator rights for this chat</h2>
          <About state={state} id={id} done={close} />
        </div>
      )}
    </Pop>
  );
}

/** Above the field for the question, as long as they are on. */
export function RightsNote({ state, id }: { state: State; id: string }) {
  if (!rights(state, id)) return null;
  return (
    <Notice
      tone="warn"
      action={
        <Button small className="-my-1" onClick={() => void off(id)}>
          Switch off
        </Button>
      }
    >
      Administrator rights are on for this chat. Every command with them asks you first.
    </Notice>
  );
}
