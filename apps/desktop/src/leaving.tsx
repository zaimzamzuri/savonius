// The desktop window is about to close although something is at work. Only the user knows what should happen with it.

import { Moon } from "lucide-react";
import { useEffect } from "react";
import { post } from "./lib/api";
import { leaving } from "./lib/live";
import { useAppState } from "./lib/state";
import { Button, Dialog, attempt } from "./ui";

export function Leaving() {
  const open = leaving.use();
  const { data: state, reload } = useAppState();
  useEffect(() => {
    if (open) void reload();
  }, [open, reload]);
  if (!open || !state) return null;
  // Nothing is at work, but somebody may ask through a bot, from another device or from another PC, or a job is planned.
  const idle = !state.unfinished && (state.reached || state.planned > 0);
  const leave = (stay: boolean) => {
    leaving.set(false);
    void attempt(() => post("/system/leave", { stay }));
  };
  return (
    <Dialog
      title={!idle ? "Something is still at work" : state.reached ? "Nobody will answer when the app is closed" : "Nothing will start when the app is closed"}
      onClose={() => leaving.set(false)}
      footer={
        <>
          <Button kind="quiet" onClick={() => leaving.set(false)}>
            Cancel
          </Button>
          <Button onClick={() => leave(false)}>Close anyway</Button>
          <Button data-first kind="main" icon={Moon} onClick={() => leave(true)}>
            {idle ? "Keep it open in the background" : "Keep working in the background"}
          </Button>
        </>
      }
    >
      {idle ? (
        <>
          {state.reached && <p>Your bots, your other devices and a PC that this one helps reach the app only while it is open.</p>}
          {state.planned > 0 && <p>{state.planned === 1 ? "A planned job starts" : `${state.planned} planned jobs start`} by {state.planned === 1 ? "itself" : "themselves"} only while the app is open.</p>}
          <p className="mt-2">In the background, the window goes away and all of this goes on. An icon beside the clock brings the window back.</p>
          <p className="mt-2 text-sm text-soft">The settings can make the background the rule.</p>
        </>
      ) : (
        <>
          <p>In the background, the window goes away and the work goes on. An icon beside the clock brings the window back.</p>
          <p className="mt-2 text-sm text-soft">If you close the app, jobs and downloads stop where they are and can go on after the next start. Only Optimize has to begin again. The settings can make the background the rule.</p>
        </>
      )}
    </Dialog>
  );
}
