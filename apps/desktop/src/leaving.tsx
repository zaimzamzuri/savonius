// The desktop window is about to close although something is at work. Only the user knows what should happen with it.

import { Moon } from "lucide-react";
import { post } from "./lib/api";
import { leaving } from "./lib/live";
import { Button, Dialog, attempt } from "./ui";

export function Leaving() {
  if (!leaving.use()) return null;
  const leave = (stay: boolean) => {
    leaving.set(false);
    void attempt(() => post("/system/leave", { stay }));
  };
  return (
    <Dialog
      title="Something is still at work"
      onClose={() => leaving.set(false)}
      footer={
        <>
          <Button kind="quiet" onClick={() => leaving.set(false)}>
            Cancel
          </Button>
          <Button onClick={() => leave(false)}>Close anyway</Button>
          <Button data-first kind="main" icon={Moon} onClick={() => leave(true)}>
            Keep working in the background
          </Button>
        </>
      }
    >
      <p>In the background, the window goes away and the work goes on. An icon beside the clock brings the window back.</p>
      <p className="mt-2 text-sm text-soft">If you close the app, jobs and downloads stop where they are and can go on after the next start. Only Optimize has to begin again. The settings can make the background the rule.</p>
    </Dialog>
  );
}
