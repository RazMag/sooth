// What a machine's timers do, in words. No Svelte here.

import type { Timer, TimerWhen } from "./api/types.ts";
import { plural, type Tone } from "./status.ts";

/** How it is, at best in one word. */
export function timerStatus({ active, next, run }: Timer): { word: string; tone: Tone } {
  if (run && ["active", "activating", "reloading", "deactivating"].includes(run.active)) return { word: "Running", tone: "ok" };
  if (active === "failed" || run?.active === "failed" || (run && run.result !== "success")) return { word: "Failed", tone: "bad" };
  if (active !== "active") return { word: "Off", tone: "quiet" };
  return next === null ? { word: "Finished", tone: "quiet" } : { word: "Waiting", tone: "ok" };
}

/** What failed first, then in the order they run. Those with nothing planned are last. */
export function inTurn(timers: Timer[]): Timer[] {
  const failed = (timer: Timer) => Number(timerStatus(timer).word !== "Failed");
  const at = ({ next }: Timer) => next ?? Infinity;
  return timers.toSorted((a, b) => failed(a) - failed(b) || (at(a) < at(b) ? -1 : at(a) > at(b) ? 1 : 0) || (a.name < b.name ? -1 : 1));
}

/** `in 5 min` */
export function until(then: number, now: number): string {
  const minutes = Math.ceil((then - now) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `in ${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `in ${hours} h`;
  return `in ${plural(Math.round(hours / 24), "day")}`;
}

function length(seconds: number): string {
  const units = [["day", 86_400], ["hour", 3_600], ["minute", 60]] as const;
  const [unit, size] = units.find(([, size]) => seconds >= size && seconds % size === 0) ?? ["second", 1];
  return plural(seconds / size, unit);
}

const SINCE = {
  timerStarted: "after the timer is turned on",
  boot: "after the machine starts",
  login: "after systemd starts for this user",
  began: "after it last started",
  ended: "after it last ended",
} as const;

const DAYS = { Mon: "Monday", Tue: "Tuesday", Wed: "Wednesday", Thu: "Thursday", Fri: "Friday", Sat: "Saturday", Sun: "Sunday" };

/** The usual ones in words. Any other is left as systemd writes it. */
function calendar(at: string): string {
  const [, day, hour, minute, every] = /^(?:(\w{3}) )?\*-\*-\* (\*|\d\d):(\d\d)(?:\/(\d+))?:00$/.exec(at) ?? [];
  if (!hour || !minute) return at;
  if (every) return hour === "*" && minute === "00" && !day && 60 % +every === 0 ? `every ${plural(+every, "minute")}` : at;
  if (hour === "*") return day ? at : minute === "00" ? "every hour" : `every hour at :${minute}`;
  const name = day ? DAYS[day as keyof typeof DAYS] : "day";
  return name ? `every ${name} at ${hour}:${minute}` : at;
}

export function schedule(all: TimerWhen[]): string {
  const each = all.map((when) => (when.what === "calendar" ? calendar(when.at) : `${length(when.seconds)} ${SINCE[when.since]}`));
  const text = each.join(", or ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}
