// What to call a unit's state, and how to talk about machines.

import type { Kind, Link, LinkProblem, Machine, Unit, UnitState } from "./api/types.ts";

export type Tone = "ok" | "bad" | "warn" | "quiet";

export interface Status {
  word: string;
  tone: Tone;
}

export function statusOf(state: UnitState | null): Status {
  if (!state) return { word: "Unknown", tone: "quiet" };
  if (state.active === "failed") return { word: "Failed", tone: "bad" };
  if (!state.loaded) return { word: "Not loaded", tone: "warn" };
  switch (state.active) {
    case "active":
      // Without a running process: something that has done its work.
      return state.sub === "running"
        ? { word: "Running", tone: "ok" }
        : { word: "Finished", tone: "quiet" };
    case "reloading":
      return { word: "Reloading", tone: "ok" };
    case "activating":
      // systemd waits before trying again after a failure.
      return state.sub.startsWith("auto-restart")
        ? { word: "Restarting", tone: "warn" }
        : { word: "Starting", tone: "quiet" };
    case "deactivating":
      return { word: "Stopping", tone: "quiet" };
    case "inactive":
      return { word: "Stopped", tone: "quiet" };
    case "other":
      return { word: "Unknown", tone: "quiet" };
  }
}

export function linkStatus(link: Link): Status {
  switch (link.state) {
    case "connecting":
      return { word: "Connecting", tone: "quiet" };
    case "online":
      return { word: "Online", tone: "ok" };
    case "offline":
      return { word: "Offline", tone: "warn" };
  }
}

/** What runs something, as opposed to what it runs with. */
const APPS: Kind[] = ["container", "kube"];
export const apps = (machine: Machine): Unit[] =>
  machine.units.filter((unit) => APPS.includes(unit.kind));

/** What to do about a machine that is offline. */
export const HELP: Record<LinkProblem, string> = {
  unknownKey: "Connect to it once with ssh on the machine sooth runs on, and accept its key.",
  changedKey:
    "It may have been reinstalled, or something is pretending to be it. Check before you accept the new key.",
  loginRefused: "Check the user name, and that this machine's SSH key is allowed to log in there.",
  unreachable: "Sooth keeps trying.",
  missingProgram: "Install it there. Sooth keeps trying.",
  other: "Sooth keeps trying.",
};

export function counts(all: Machine[]): { running: number; failed: number } {
  const online = all.filter((machine) => machine.link.state === "online").flatMap(apps);
  const count = (word: string) => online.filter((u) => statusOf(u.state).word === word).length;
  return { running: count("Running"), failed: count("Failed") };
}

/** What a unit is called on screen: its file without the ending. */
export const nameOf = (file: string): string => file.slice(0, file.lastIndexOf("."));

/** What some errors begin with. A program is called what it's called. */
const PROGRAM = /^(systemd|journalctl|podman|ssh)\b/;

/** An error's text as a sentence. They come without a capital and a full stop. */
export function sentence(text: string): string {
  const start = PROGRAM.test(text) ? text : text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(start) ? start : `${start}.`;
}

export function plural(count: number, one: string): string {
  return `${count} ${one}${count === 1 ? "" : "s"}`;
}

export function ago(then: number, now: number): string {
  const minutes = Math.floor((now - then) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${plural(days, "day")} ago`;
  return new Date(then).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
}
