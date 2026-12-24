// Numbers and times for people.

const language = navigator.language || "en";
const plain = new Intl.NumberFormat(language, { maximumFractionDigits: 1 });
const short = new Intl.NumberFormat(language, { notation: "compact", maximumFractionDigits: 1 });
const clock = new Intl.DateTimeFormat(language, { hour: "numeric", minute: "2-digit" });
const date = new Intl.DateTimeFormat(language, { day: "numeric", month: "short" });
const dateYear = new Intl.DateTimeFormat(language, { day: "numeric", month: "short", year: "numeric" });
const weekday = new Intl.DateTimeFormat(language, { weekday: "long" });
const month = new Intl.DateTimeFormat(language, { month: "long", year: "numeric" });

export const number = (n: number) => plain.format(n);
/** 12,345 as it is, 1.2M from there on. */
export const brief = (n: number) => (Math.abs(n) < 100_000 ? plain.format(n) : short.format(n));
export const compact = (n: number) => short.format(n);
export const percent = (n: number) => `${Math.round(n * 100)}%`;
export const plural = (n: number, one: string, many = `${one}s`) => `${plain.format(n)} ${n === 1 ? one : many}`;

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let n = bytes;
  let unit = "";
  for (unit of units) {
    n /= 1024;
    if (n < 1024) break;
  }
  return `${plain.format(n)} ${unit}`;
}

export function took(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(s < 10 ? 1 : 0)} s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m} min ${Math.round(s % 60)} s` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

const startOfDay = (t: number) => new Date(t).setHours(0, 0, 0, 0);
const DAY = 86_400_000;
export const daysAgo = (t: number) => Math.round((startOfDay(Date.now()) - startOfDay(t)) / DAY);

export const time = (t: number) => clock.format(t);
export function when(t: number): string {
  const days = daysAgo(t);
  if (days === 0) return clock.format(t);
  if (days === 1) return `yesterday, ${clock.format(t)}`;
  if (days === -1) return `tomorrow, ${clock.format(t)}`;
  return `${(Math.abs(days) < 300 ? date : dateYear).format(t)}, ${clock.format(t)}`;
}
/** For lists in which the day matters: "Today, 14:05". */
export function moment(t: number): string {
  const text = daysAgo(t) === 0 ? `today, ${clock.format(t)}` : when(t);
  return text[0].toUpperCase() + text.slice(1);
}
export const day = (t: number) => (Math.abs(daysAgo(t)) < 300 ? date : dateYear).format(t);
/** For a day that came as text. Empty if it is none. */
export const dayOf = (text: string) => {
  const t = Date.parse(text);
  return Number.isNaN(t) ? "" : day(t);
};
/** The heading a conversation is listed under. */
export function era(t: number): string {
  const days = daysAgo(t);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return weekday.format(t);
  if (days < 30) return "Earlier this month";
  return month.format(t);
}
/** "in 5 min", for a moment to come. */
export function until(t: number): string {
  const ms = t - Date.now();
  if (ms <= 0) return "now";
  if (ms < 60_000) return `in ${Math.ceil(ms / 1000)} s`;
  if (ms < 3_600_000) return `in ${Math.ceil(ms / 60_000)} min`;
  return ms < 20 * 3_600_000 ? `at ${clock.format(t)}` : when(t);
}
