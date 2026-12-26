// Pairs another PC with this one: it shows a code, and that is typed here.

import { Link2 } from "lucide-react";
import { useEffect, useState } from "react";
import { type Problem, asProblem, post } from "../../lib/api";
import { go } from "../../lib/route";
import { oneLine } from "../../lib/system";
import type { FoundPc, State } from "../../lib/types";
import { Badge, Button, CopyButton, Dialog, Field, Input, Trouble, cx, toast } from "../../ui";
import { Rotor } from "../../ui/rotor";

const ELSEWHERE = "elsewhere";

/** Those that were found, and the place for an address. Exported for the tests. */
export function Places({ found, chosen, onPick }: { found: FoundPc[] | null; chosen: string; onPick: (address: string) => void }) {
  const one = (address: string, name: string, note: string, open?: boolean) => (
    <label key={address} className={cx("flex items-center gap-3 rounded-lg border px-3 py-2 transition-colors", chosen === address ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
      <input type="radio" name="pc" className="accent-accent" checked={chosen === address} onChange={() => onPick(address)} />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium">{name}</span>
        {note && <span className="block text-[0.8125rem] text-faint">{note}</span>}
      </span>
      {open && <Badge tone="good">shows a code</Badge>}
    </label>
  );
  return (
    <fieldset className="flex flex-col gap-1.5">
      <legend className="mb-1 flex items-center gap-2 text-[0.8125rem] font-medium">
        Which PC? <span className="flex items-center gap-1.5 font-normal text-faint"><Rotor size={13} turning /> looking in your network</span>
      </legend>
      {found?.map((f) => one(f.address, f.name, [f.address, f.ours && "helps this computer already"].filter(Boolean).join(", "), f.open))}
      {found?.length === 0 && <p className="text-[0.8125rem] text-soft">None was found so far. Is it switched on, and does it help? Then give its address.</p>}
      {one(ELSEWHERE, "Another address", "")}
    </fieldset>
  );
}

export function AddPc({ brand, onClose }: { brand: State["brand"]; onClose: () => void }) {
  const [found, setFound] = useState<FoundPc[] | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  useEffect(() => {
    let [open, timer] = [true, 0];
    // Somebody goes to the other PC now and switches something on there. It turns up by itself.
    const look = async () => {
      const all = await post<FoundPc[]>("/pcs/look").catch(() => null);
      if (!open) return;
      if (all) setFound(all);
      timer = window.setTimeout(look, 2000);
    };
    void look();
    return () => {
      open = false;
      clearTimeout(timer);
    };
  }, []);
  // Until somebody chooses: the one that shows a code is meant.
  const fresh = found?.filter((f) => !f.ours) ?? [];
  const chosen = picked ?? (fresh.find((f) => f.open) ?? fresh[0])?.address ?? ELSEWHERE;
  const address = chosen === ELSEWHERE ? typed.trim() : chosen;
  const pair = async () => {
    setBusy(true);
    setError(null);
    try {
      const pc = await post<{ id: string; name: string }>("/pcs", { address, code });
      toast(`${pc.name} helps this computer now.`);
      go(`/pcs/${pc.id}`);
      onClose();
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Add a PC"
      width="38rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" icon={Link2} busy={busy} disabled={!address || !code.trim()} onClick={pair}>
            Pair them
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          if (address && code.trim() && !busy) void pair();
        }}
      >
        <ol className="flex list-decimal flex-col gap-1.5 pl-5 marker:text-faint">
          <li>
            Install {brand.name} on the other PC, with this line there:
            {[
              ["Windows", "windows"],
              ["Mac", "macos"],
            ].map(([name, system]) => {
              const { where, line } = oneLine(brand.website, system);
              return (
                <span key={system} className="mt-1 flex items-center gap-2 rounded-lg bg-sunken py-1 pr-1 pl-3">
                  <span className="min-w-0 flex-1">
                    <span className="block text-xs text-soft">
                      {name}, in {where}
                    </span>
                    <code className="text-[0.82rem] break-all select-all">{line}</code>
                  </span>
                  <CopyButton text={line} label={`Copy the line for ${name}`} />
                </span>
              );
            })}
          </li>
          <li>Open My PCs there, choose Help another PC, and switch it on.</li>
          <li>It shows a code. Type it here.</li>
        </ol>
        <Places found={found} chosen={chosen} onPick={setPicked} />
        {chosen === ELSEWHERE && (
          <Field label="Its address" note="The other PC shows it below the code. With Tailscale on both, its address there works too.">
            {(id) => <Input id={id} value={typed} placeholder="192.168.1.20" onChange={(e) => setTyped(e.target.value)} />}
          </Field>
        )}
        <Field label="Code from the other PC">
          {(id) => <Input id={id} value={code} autoComplete="off" placeholder="xxxx-xxxx-xxxx" onChange={(e) => setCode(e.target.value)} className="w-52! font-mono tracking-wider" />}
        </Field>
        {error && <Trouble error={error} />}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
