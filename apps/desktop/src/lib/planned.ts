// Jobs that start by themselves, in words for people. When one starts next is worked out by the engine.

import { useData } from "./data";
import { daysAgo, plural, time, when } from "./format";
import type { PlannedBy, PlannedList, When } from "./types";

export const usePlanned = () => useData<PlannedList>("/planned", "planned", "runs");

export const KINDS: Record<When["kind"], string> = {
  week: "At set times",
  month: "Once a month",
  every: "Again and again",
  once: "Only once",
  files: "When files change",
  allowance: "When a free allowance is back",
};

export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

const together = (all: string[]) => (all.length < 2 ? all.join("") : `${all.slice(0, -1).join(", ")} and ${all.at(-1)}`);

/** "17:30" as this device writes it. It is a time on the wall and no moment, so it stays what it is in another country. */
const clock = (text: string) => {
  const [hours, minutes] = text.split(":").map(Number);
  return time(new Date(2000, 0, 1, hours, minutes).getTime());
};

function days(all: number[]): string {
  const chosen = [...new Set(all)].sort();
  if (!chosen.length || chosen.length === 7) return "Every day";
  if (chosen.join("") === "12345") return "Monday to Friday";
  if (chosen.length === 1) return `Every ${DAYS[chosen[0] - 1]}`;
  return `On ${together(chosen.map((d) => DAYS[d - 1]))}`;
}

function every(minutes: number): string {
  if (minutes >= 2880 && minutes % 1440 === 0) return `Every ${plural(minutes / 1440, "day")}`;
  if (minutes % 60 === 0) return minutes === 60 ? "Every hour" : `Every ${plural(minutes / 60, "hour")}`;
  return minutes === 1 ? "Every minute" : `Every ${plural(minutes, "minute")}`;
}

/** `service`: the name of a connected service. */
export function whenText(w: When, service: (account: string) => string | undefined = () => undefined): string {
  switch (w.kind) {
    case "once":
      return `Once, ${when(new Date(w.at).getTime())}`;
    case "week":
      return `${days(w.days)} at ${together([...w.times].sort().map(clock))}`;
    case "month": {
      const day = w.day === 31 ? "the last day" : w.day > 28 ? `day ${w.day}, or the last day,` : `day ${w.day}`;
      return `On ${day} of every month at ${together([...w.times].sort().map(clock))}`;
    }
    case "every":
      return every(w.minutes);
    case "files":
      return w.pattern ? `When files like ${w.pattern} change` : "When files change";
    case "allowance":
      return `When ${w.account ? `the free allowance at ${service(w.account) ?? "a service that is gone"}` : "a free allowance"} is back`;
  }
}

const own = Intl.DateTimeFormat().resolvedOptions().timeZone;
/** Whether the clock of the PC shows another time than the one of this device: a telephone may be in another country. */
export const isElsewhere = (zone: string | null, here = own) => !!zone && zone !== here;
/** A moment by the clock of the PC. */
export function pcTime(t: number, zone: string | null, here = own): string {
  if (!isElsewhere(zone, here)) return when(t);
  const year = Math.abs(daysAgo(t)) < 300 ? undefined : "numeric";
  try {
    return new Intl.DateTimeFormat(navigator.language || "en", { weekday: "short", day: "numeric", month: "short", year, hour: "numeric", minute: "2-digit", timeZone: zone! }).format(t);
  } catch {
    // A zone that this device has never heard of.
    return when(t);
  }
}
/** A start that is still to come. "8:00" alone could be any day. */
export const startText = (t: number, zone: string | null, here = own) => (!isElsewhere(zone, here) && daysAgo(t) === 0 ? `today, ${time(t)}` : pcTime(t, zone, here));

export const whyText = (by: PlannedBy) =>
  ({
    time: "it was time for it",
    missed: "its time came while the app was not running",
    files: "files have changed",
    allowance: "a free allowance is back",
    hand: "you have started it",
  })[by.why] ?? "it was planned";

// The form ---------------------------------------------------------------------------------------

/** What the user fills in for every kind of start, so that nothing is lost by looking at another one. */
export interface Form {
  kind: When["kind"];
  at: string;
  days: number[];
  times: string[];
  day: string;
  amount: string;
  /** In minutes. */
  unit: "1" | "60" | "1440";
  pattern: string;
  calm: string;
  account: string;
}

const two = (n: number) => String(n).padStart(2, "0");
/** Tomorrow at eight, in the form that a field for a moment wants. */
export function tomorrow(now = new Date()): string {
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}T08:00`;
}

export function formOf(w?: When): Form {
  const f: Form = { kind: w?.kind ?? "week", at: tomorrow(), days: [], times: ["08:00"], day: "1", amount: "1", unit: "60", pattern: "", calm: "30", account: "" };
  if (!w) return f;
  switch (w.kind) {
    case "once":
      return { ...f, at: w.at };
    case "week":
      return { ...f, days: w.days, times: w.times };
    case "month":
      return { ...f, day: String(w.day), times: w.times };
    case "every": {
      const unit = w.minutes % 1440 === 0 ? 1440 : w.minutes % 60 === 0 ? 60 : 1;
      return { ...f, amount: String(w.minutes / unit), unit: String(unit) as Form["unit"] };
    }
    case "files":
      return { ...f, pattern: w.pattern, calm: String(w.calm) };
    case "allowance":
      return { ...f, account: w.account ?? "" };
  }
}

/** Nonsense stays nonsense: the engine says what is wrong with it. Only what is no number at all becomes 0. */
const whole = (text: string, most: number) => Math.min(Math.max(Math.round(Number(text.replace(",", "."))) || 0, 0), most);

export function whenOf(f: Form): When {
  switch (f.kind) {
    case "once":
      return { kind: "once", at: f.at };
    case "week":
      return { kind: "week", days: f.days.length === 7 ? [] : [...f.days].sort(), times: f.times.filter(Boolean) };
    case "month":
      return { kind: "month", day: whole(f.day, 99), times: f.times.filter(Boolean) };
    case "every":
      return { kind: "every", minutes: Math.round((Number(f.amount.replace(",", ".")) || 0) * Number(f.unit)) };
    case "files":
      return { kind: "files", pattern: f.pattern.trim(), calm: whole(f.calm, 1_000_000) };
    case "allowance":
      return { kind: "allowance", account: f.account || null };
  }
}
