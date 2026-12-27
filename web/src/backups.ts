// Backups of volumes, in words. No Svelte here.

import type { AfterProblem, BackupStep, Machine, Unit } from "./api/types.ts";
import { allowed } from "./status.ts";

export interface Job {
  id: number;
  machine: string;
  /** Such as "systemd-db". */
  volume: string;
  what: "backUp" | "restore";
  /** When the backup was made that is restored. */
  from?: number;
  step?: BackupStep;
  /** Whether anyone was stopped for it. */
  stopped: boolean;
  problem?: Error;
  after?: AfterProblem;
  over: boolean;
}

/** Such as "27 Dec 2026, 14:30". */
export const taken = (at: number): string =>
  new Date(at).toLocaleString("en-GB", { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });

const using = ({ units }: Machine, volumes: string[]): Unit[] =>
  units.filter((unit) => unit.kind !== "volume" && unit.kind !== "build" && unit.volumes.some((name) => volumes.includes(name)));

/** Who uses one of these volumes and is up. */
export const stoppedFor = (machine: Machine, volumes: string[]): Unit[] => using(machine, volumes).filter(({ state }) => allowed(state).includes("stop"));

/** Who uses it and is down, but could be up. */
export const downWith = (machine: Machine, volume: string): Unit[] =>
  using(machine, [volume]).filter(({ state }) => allowed(state).length > 0 && !allowed(state).includes("stop"));

/** What it's doing now. */
export function doing({ what, step }: Job): string {
  switch (step) {
    case undefined:
    case "checking":
      return "Checking…";
    case "waiting":
      return "Waiting for another one…";
    case "stopping":
      return "Stopping containers…";
    case "copying":
      return "Copying…";
    case "restoring":
      return "Restoring…";
    default:
      return what === "backUp" || step === "starting" ? "Starting containers…" : "Restoring…";
  }
}

/** What is true now, if it didn't work. */
export function failure({ what, volume, after }: Job): string {
  const backUp = what === "backUp";
  switch (after) {
    case "notWhole":
      return `${volume} isn't whole`;
    case "notStarted":
      return backUp ? "The backup is made, but not everything is up again" : "It's restored, but not everything is up again";
    case "unknown":
      return "The connection was lost";
    default:
      return backUp ? `${volume} wasn't backed up` : `${volume} wasn't restored`;
  }
}

/** And what that means. */
export function meaning({ what, after, stopped }: Job): string {
  switch (after) {
    case "notWhole":
      return "It was emptied, and then the backup couldn't be put in. What uses it stays stopped, so that it doesn't start with half of its data. Restore a backup again, this one or another.";
    case "notStarted":
      return "Its log may say why.";
    case "unknown":
      return `The machine goes on by itself, and starts the containers again. ${what === "backUp" ? "If the backup works, it will be in the list." : "Look at the containers when it's back."}`;
    default:
      return stopped ? "What was stopped for it was started again, and nothing in the volume has changed." : "Nothing was stopped, and nothing in the volume has changed.";
  }
}
