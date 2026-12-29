import { broughtCommit, Problem } from "../api/client.ts";
import type { Committed, GitTarget, SyncFailure } from "../api/types.ts";

/** Where a commit is on its way to a machine: `failed` if the machine has it, or doesn't, but not
 *  all is well, `away` if the machine is, `waits` if its folder is only synced when someone asks,
 *  and an error if sooth couldn't find out. */
export type Way =
  | { state: "busy" | "there" | "away" | "waits" }
  | { state: "failed"; failure: SyncFailure }
  | { state: "unknown"; problem: Error };

/** Those that were made here. Goes on while other pages are looked at. */
class Commits {
  /** By machine, sync and commit. Replaced, never changed in place. */
  all = $state.raw<Record<string, Way | undefined>>({});

  of({ machine, sync }: GitTarget, commit: string): Way | undefined {
    return this.all[`${machine}/${sync}/${commit}`];
  }

  /** How it is where the commit was made. */
  first({ commit, targets }: Committed): Way | undefined {
    return this.of(targets[0]!, commit);
  }

  /** Whether everyone has it, and all is well. */
  arrived({ commit, targets }: Committed): boolean {
    return targets.every((target) => this.of(target, commit)?.state === "there");
  }

  /** Gives for each target when it's over there. */
  follow({ commit, targets }: Committed): Promise<void>[] {
    return targets.map((target) => this.#one(target, commit));
  }

  async #one(target: GitTarget, commit: string) {
    const { machine, sync } = target;
    const set = (way: Way) => (this.all = { ...this.all, [`${machine}/${sync}/${commit}`]: way });
    set({ state: "busy" });
    try {
      const { failure, waits } = await broughtCommit(target, commit);
      set(failure ? { state: "failed", failure } : { state: waits ? "waits" : "there" });
    } catch (e) {
      const away = e instanceof Problem && e.code === "offline";
      set(away ? { state: "away" } : { state: "unknown", problem: e as Error });
    }
  }

  forget() {
    this.all = {};
  }
}

export const commits = new Commits();
