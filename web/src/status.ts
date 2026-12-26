// What to call a unit's state, and how to talk about machines.

import type { Action, Kind, Link, LinkProblem, Machine, Unit, UnitState } from "./api/types.ts";
import { STARTS } from "./templates.ts";

export type Tone = "ok" | "bad" | "warn" | "quiet";

export interface Status {
  word: string;
  tone: Tone;
}

export function statusOf(state: UnitState | null, kind: Kind = "container"): Status {
  if (!state) return { word: "Unknown", tone: "quiet" };
  if (state.active === "failed") return { word: "Failed", tone: "bad" };
  if (!state.loaded) return { word: "Not loaded", tone: "warn" };
  switch (state.active) {
    case "active":
      // Without a running process: something that has done its work.
      if (state.sub === "running") return { word: "Running", tone: "ok" };
      return { word: STARTS.includes(kind) ? "Finished" : "Ready", tone: "quiet" };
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
      // A volume may well be there from before.
      return { word: STARTS.includes(kind) ? "Stopped" : "Not started", tone: "quiet" };
    case "other":
      return { word: "Unknown", tone: "quiet" };
  }
}

/** Whether someone should look at it. Nobody knows that of a machine that is away. */
export function isTrouble({ link }: Machine, { state, kind }: Unit): boolean {
  return link.state === "online" && ["bad", "warn"].includes(statusOf(state, kind).tone);
}

/** What can be asked of a unit in this state. Never both start and restart. */
export function allowed(state: UnitState | null): Action[] {
  switch (state?.active) {
    case "active":
    case "reloading":
      // One that runs without its file can still be stopped, but not come back.
      return state.loaded ? ["restart", "stop"] : ["stop"];
    case "activating":
      return state.sub.startsWith("auto-restart") ? ["restart", "stop"] : ["stop"];
    case "failed":
      return state.loaded ? ["restart"] : [];
    case "inactive":
      return state.loaded ? ["start"] : [];
    default:
      return [];
  }
}

/** Why a unit can't be started, where its status doesn't say it. */
export function whyNot(state: UnitState | null): string | undefined {
  if (!state) return "This is a template, or a file that makes no service.";
  if (!state.loaded) return "Systemd doesn't know this service. Podman may not be able to read its file.";
  return undefined;
}

/** Once it has worked. */
export const DONE: Record<Action, string> = {
  start: "Started",
  stop: "Stopped",
  restart: "Restarted",
};

/** While it's being done. */
export const DOING: Record<Action, string> = {
  start: "Starting…",
  stop: "Stopping…",
  restart: "Restarting…",
};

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
export const APPS: Kind[] = ["container", "kube"];
export const apps = (machine: Machine): Unit[] =>
  machine.units.filter((unit) => APPS.includes(unit.kind));

interface Help {
  /** What to do about it. */
  text: string;
  /** Sooth can't tell when it's solved, so there has to be a button. */
  byHand: boolean;
}

/** For a machine that is offline. When sooth tries again by itself is decided in
 *  crates/host/src/machine.rs. */
export const HELP: Record<LinkProblem, Help> = {
  unknownKey: {
    text: "Connect to it once with ssh on the machine sooth runs on, and accept its key.",
    byHand: true,
  },
  changedKey: {
    text: "It may have been reinstalled, or something is pretending to be it. Check before you accept the new key.",
    byHand: true,
  },
  loginRefused: {
    text: "Check the user name, and that this machine's SSH key is allowed to log in there. Sooth tries again every few minutes.",
    byHand: true,
  },
  missingProgram: { text: "Install it there, then try again.", byHand: true },
  unreachable: { text: "Sooth keeps trying.", byHand: false },
  other: { text: "Sooth keeps trying.", byHand: false },
};

export function counts(all: Machine[]): { running: number; failed: number } {
  const online = all.filter((machine) => machine.link.state === "online").flatMap(apps);
  const count = (word: string) => online.filter((u) => statusOf(u.state).word === word).length;
  return { running: count("Running"), failed: count("Failed") };
}

/** What a unit is called on screen: its file without the ending. */
export const nameOf = (file: string): string => file.slice(0, file.lastIndexOf("."));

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
