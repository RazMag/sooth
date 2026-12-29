// What to call a unit's state, and how to talk about machines.

import type { Action, Facts, Kind, Link, LinkProblem, Machine, Unit, UnitState } from "./api/types.ts";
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

/** The same, but a sync only runs for a moment, and otherwise waits for the next time. */
export function unitStatus({ state, kind, syncs }: Unit): Status {
  if (syncs !== null && state?.loaded) {
    if (state.active === "inactive") return { word: "Waiting", tone: "quiet" };
    if (state.active === "activating") return { word: "Syncing", tone: "ok" };
  }
  return statusOf(state, kind);
}

/** Whether someone should look at it. Nobody knows that of a machine that is away. */
export function isTrouble({ link }: Machine, unit: Unit): boolean {
  return link.state === "online" && ["bad", "warn"].includes(unitStatus(unit).tone);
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

/** Why a service failed, as systemd has it. */
const RESULTS: Record<string, string> = {
  "exit-code": "It ended with an error.",
  signal: "It was killed.",
  "core-dump": "It crashed.",
  "oom-kill": "It was killed because there was no memory left.",
  timeout: "It took too long to start or stop.",
  watchdog: "It stopped answering.",
  "start-limit-hit": "It failed too often in a short time, so systemd gave up.",
  resources: "Systemd couldn't start it.",
  dependency: "Something it needs didn't start.",
};

/** What isn't known stays as systemd has it. */
export const whyFailed = (result: string) => RESULTS[result] ?? `Systemd says: ${result}.`;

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
/** Without what syncs a folder: nobody wonders why that isn't running. */
export const apps = (machine: Machine): Unit[] =>
  machine.units.filter((unit) => APPS.includes(unit.kind) && unit.syncs === null);

interface Help {
  /** What to do about it, if there is something. */
  text?: string;
  /** Only true of a machine sooth has, not of one that is being added. */
  retries?: string;
  /** Sooth can't tell when it's solved, so there has to be a button. */
  byHand: boolean;
}

/** For a machine that is offline. When sooth tries again by itself is decided in
 *  crates/host/src/machine.rs. */
export const HELP: Record<LinkProblem, Help> = {
  unknownKey: {
    text: "Compare the key it shows with the machine's own, then trust it.",
    byHand: true,
  },
  changedKey: {
    text: "It may have been reinstalled, or something is pretending to be it. If you know why, remove the old key as ssh says, on the machine sooth runs on. Then try again: sooth shows you the new one.",
    byHand: true,
  },
  loginRefused: {
    text: "Check the user name, and that the SSH key of the user sooth runs as is allowed to log in there.",
    retries: "Sooth tries again every few minutes.",
    byHand: true,
  },
  missingProgram: { text: "Install it there, then try again.", byHand: true },
  unreachable: { retries: "Sooth keeps trying.", byHand: false },
  other: { retries: "Sooth keeps trying.", byHand: false },
};

export interface Check {
  name: string;
  ok: boolean;
  word: string;
  /** What it means and what to do, if it isn't ok. */
  text?: string;
  /** What sooth can do about it itself. */
  can?: "linger";
}

/** What a machine needs besides a connection. */
export function health({ podman, generator, linger, user }: Facts): Check[] {
  return [
    podman
      ? { name: "Podman", ok: true, word: podman }
      : { name: "Podman", ok: false, word: "Not installed", text: "Install podman there, then check again." },
    generator
      ? { name: "Quadlet support", ok: true, word: "Found" }
      : {
          name: "Quadlet support",
          ok: false,
          word: "Missing",
          text: "This part of podman turns quadlets into services. It comes with podman 4.4 and newer.",
        },
    linger
      ? { name: "Runs without a login", ok: true, word: "On" }
      : {
          name: "Runs without a login",
          ok: false,
          word: "Off",
          text: `Its containers stop when the user ${user} logs out, and don't start at boot. Systemd calls this lingering.`,
          can: "linger",
        },
  ];
}

/** Such as "8 of 9 running". Offline nobody knows what runs. */
export function running(machine: Machine): string {
  const all = apps(machine).length;
  if (all === 0) return "No containers";
  return machine.link.state === "online" ? `${counts([machine]).running} of ${all} running` : plural(all, "container");
}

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
  const date = new Date(then);
  const year = date.getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString("en-GB", { day: "numeric", month: "short", year });
}
