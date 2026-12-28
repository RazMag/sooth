import { broughtCommit } from "../api/client.ts";
import type { SyncFailure } from "../api/types.ts";

/** Where a commit is on its way to a machine: `failed` if the machine has it, or doesn't, but not
 *  all is well, and an error if sooth couldn't find out. */
export type Way = { state: "busy" | "there" } | { state: "failed"; failure: SyncFailure } | { state: "unknown"; problem: Error };

/** Those that were made here. Goes on while other pages are looked at. */
class Commits {
  /** By machine and commit. Replaced, never changed in place. */
  all = $state.raw<Record<string, Way | undefined>>({});

  of(machine: string, commit: string): Way | undefined {
    return this.all[`${machine}/${commit}`];
  }

  /** Whether all is well in the end. */
  async follow(machine: string, commit: string): Promise<boolean> {
    const set = (way: Way) => (this.all = { ...this.all, [`${machine}/${commit}`]: way });
    set({ state: "busy" });
    try {
      const failure = await broughtCommit(machine, commit);
      set(failure ? { state: "failed", failure } : { state: "there" });
      return !failure;
    } catch (e) {
      set({ state: "unknown", problem: e as Error });
      return false;
    }
  }

  forget() {
    this.all = {};
  }
}

export const commits = new Commits();
