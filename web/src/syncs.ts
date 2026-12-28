// Which folders come from git. No Svelte here. Everything else about them is in
// pages/machines/syncs.ts, or it would be in the first load.

import type { Machine, Unit } from "./api/types.ts";

/** The quadlets that bring a folder up to date. */
export const syncUnits = ({ units }: Machine): Unit[] => units.filter(({ syncs }) => syncs !== null);

/** The one that brings this folder. */
export const syncOf = (machine: Machine, folder: string): Unit | undefined =>
  syncUnits(machine).find(({ syncs }) => syncs === folder);

/** The folder that comes from git and has this one in it, or is it. */
export function syncedFolder(machine: Machine, folder: string): string | undefined {
  return syncUnits(machine)
    .map(({ syncs }) => syncs!)
    .find((synced) => `${folder}/`.startsWith(`${synced}/`));
}

/** As much of a commit's name as anyone needs. */
export const short = (commit: string): string => commit.slice(0, 7);
