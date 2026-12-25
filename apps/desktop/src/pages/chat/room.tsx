// How full the memory of the model is, and whether the chat has to stay on the user's own computers.

import { House } from "lucide-react";
import { patch } from "../../lib/api";
import { number, percent } from "../../lib/format";
import { useModels } from "../../lib/state";
import type { Conversation, Model, Stored } from "../../lib/types";
import { Button, Link, Pop, ask, attempt, cx } from "../../ui";

export interface Held {
  /** The one that answers next, or answered last. */
  model: Model;
  /** What it had to go through for the last answer, and the answer itself. */
  tokens: number;
  /** What it can hold. */
  most: number;
}

/** Null: nobody has said how much it was. */
export function heldBy(messages: Stored[], models: Model[], route: string | null): Held | null {
  const last = messages.findLast((m) => m.role === "assistant" && !m.simulated && m.usage?.input_tokens);
  if (!last) return null;
  const model = models.find((m) => m.id === (route ?? last.route_id));
  const most = model?.caps.context_window;
  if (!model || !most) return null;
  return { model, tokens: (last.usage!.input_tokens ?? 0) + (last.usage!.output_tokens ?? 0), most };
}

export function Room({ messages, route, fill }: { messages: Stored[]; route: string | null; fill: number }) {
  const { data = [] } = useModels();
  const held = heldBy(messages, data, route);
  if (!held) return null;
  const part = Math.min(1, held.tokens / held.most);
  const tone = part > 0.9 ? "text-bad" : part > fill ? "text-warn" : "text-accent";
  const label = `The model's memory is ${percent(part)} full`;
  return (
    <Pop
      side="top"
      align="end"
      label="The model's memory"
      trigger={(p) => (
        <button type="button" aria-label={label} data-tip={label} className="grid size-8 place-items-center rounded-lg hover:bg-sunken" {...p}>
          <span aria-hidden className={cx("size-4 rounded-full", tone)} style={{ background: `conic-gradient(currentColor ${part * 360}deg, var(--line) 0)`, mask: "radial-gradient(closest-side, transparent 58%, #000 62%)" }} />
        </button>
      )}
    >
      {(close) => (
        <div className="flex w-72 flex-col gap-2 p-3.5 text-sm">
          <h3 className="text-[0.95rem]">{percent(part)} full</h3>
          <p className="text-soft">
            The last answer took {number(held.tokens)} tokens. {held.model.name} can hold {number(held.most)}.
          </p>
          <p className="text-soft">When it gets full, the oldest part goes along as a summary. Nothing is deleted, and the model can still look it up.</p>
          <Link to="/settings/memory" onClick={close} className="text-[0.8375rem]">
            Settings for long chats
          </Link>
        </div>
      )}
    </Pop>
  );
}

/** A private note was used here, so nobody else gets to read the chat. */
export function AtHome({ c }: { c: Conversation }) {
  if (!c.at_home) return null;
  const lift = async () => {
    const yes = await ask({ title: "Let other models answer here, too?", text: "They get to read the whole chat, also what your private notes have said in it.", yes: "Let them" });
    if (yes !== null) await attempt(() => patch(`/conversations/${c.id}`, { at_home: false }), "Other models may answer here now.");
  };
  return (
    <Pop
      side="top"
      label="This chat stays on your PCs"
      trigger={(p) => (
        <Button kind="quiet" small icon={House} className="h-7 gap-1.5 px-2 text-[0.8125rem]" {...p}>
          <span className="max-sm:sr-only">Stays on your PCs</span>
        </Button>
      )}
    >
      {(close) => (
        <div className="flex w-72 flex-col gap-2.5 p-3.5 text-sm">
          <p className="text-soft">A private note was used in this chat, so only models on your own PCs answer here.</p>
          <Button
            small
            className="self-start"
            onClick={() => {
              close();
              void lift();
            }}
          >
            Let other models answer, too
          </Button>
        </div>
      )}
    </Pop>
  );
}
