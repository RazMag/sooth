// The syncs of a machine in words, and what can be chosen for one. No Svelte here.

import type { GitCommit, GitSync, Machine, SyncFailure, SyncSchedule, SyncStep, Unit } from "../../api/types.ts";
import type { Status } from "../../status.ts";
import { syncUnits } from "../../syncs.ts";
import { schedule } from "../../timers.ts";

/** Whether that sync is at work now. */
export const isSyncing = (unit: Unit | undefined): boolean => unit?.state?.active === "activating";

/** Changes whenever there may be news of a machine's syncs. */
export const newsOf = (machine: Machine): string =>
  syncUnits(machine)
    .map(({ file, state }) => `${file} ${state?.active}`)
    .join("\n");

export const TITLES: Record<SyncStep, string> = {
  prepare: "Something on the machine is in the way",
  fetch: "Can't get the repository",
  check: "The new files can't be used",
  pull: "Can't download an image",
  stop: "A container that was removed doesn't stop",
  update: "Can't change the files",
  load: "Systemd doesn't take the new files",
  start: "Not everything started",
};

/** What went wrong and left no word of it is in the log. */
export const isSilent = (sync: GitSync, unit: Unit | undefined): boolean =>
  sync.failures.length === 0 && unit?.state?.active === "failed";

export const short = (commit: string): string => commit.slice(0, 7);

/** What happens next, if nobody does anything. */
export function outlook({ step, commit, again }: SyncFailure, { commit: now, timer }: GitSync): string {
  const next = timer ? "The next sync tries again." : "Sync now tries again.";
  if (step === "start") return "The new files are in place. Fix it in the repository, or look at the container's log in Apps.";
  const untouched = step === "check" || step === "pull" || step === "load";
  const before = untouched && commit && now && commit !== now.id ? `Everything stays as it was in ${short(now.id)}. ` : "";
  if (again) return `${before}${next}`;
  return `${before}${commit ? short(commit) : "This"} isn't tried again by itself: push a newer commit, or press Sync now.`;
}

export function syncStatus(sync: GitSync, unit: Unit | undefined): Status {
  if (isSyncing(unit)) return { word: "Syncing", tone: "ok" };
  if (sync.failures.length > 0 || isSilent(sync, unit)) return { word: "Failed", tone: "bad" };
  if (unit?.state && !unit.state.loaded) return { word: "Not loaded", tone: "warn" };
  if (!sync.commit) return { word: "Not synced yet", tone: "quiet" };
  // Its timer is there, but someone has turned it off.
  if (sync.timer && sync.timer.active !== "active") return { word: "Timer off", tone: "warn" };
  return { word: "Up to date", tone: "ok" };
}

/** `4f2c9aa Update caddy` */
export const commitLine = ({ id, subject }: GitCommit): string => `${short(id)} ${subject}`.trim();

export type Often = SyncSchedule & { label: string };

/** In the form systemd gives them back. */
const OFTEN = ["*-*-* *:00/5:00", "*-*-* *:00/15:00", "*-*-* *:00:00", "*-*-* 04:00:00"];
const words = (at: string) => schedule([{ what: "calendar", at }]);

/** How often it can sync. The first is what it does now, or what a new one should do. */
export function choices(sync?: GitSync): Often[] {
  const often: Often[] = OFTEN.map((at) => ({ what: "calendar", at, label: words(at) }));
  const all: Often[] = [...often, { what: "never", label: "Only when asked" }];
  if (!sync) return all;
  const waits = sync.timer?.waitsFor ?? [];
  const now = sync.timer
    ? often.find((one) => waits.length === 1 && waits[0]!.what === "calendar" && one.what === "calendar" && one.at === waits[0]!.at)
    : all.at(-1);
  if (now) return [{ ...now, what: "keep" }, ...all.filter((one) => one !== now)];
  return [{ what: "keep", label: schedule(waits) || "As it is now" }, ...all];
}

/** Whether git gets there with a key. Undefined if it isn't an address, as far as anyone can tell so far. */
export function takesKey(remote: string): boolean | undefined {
  const address = remote.trim();
  if (/^https?:\/\//.test(address)) return false;
  return /^ssh:\/\/|^[^/:]+:[^:]/.test(address) || undefined;
}

/** What a sync's secret is called if nobody wants anything else. */
export const secretFor = (folder: string, key: boolean): string => `${folder.replace(/\//g, "-")}-sync-${key ? "key" : "token"}`;
