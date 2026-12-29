import type { Committed } from "../../api/types.ts";
import type { UnitAddress } from "../../router.svelte.ts";
import { actions } from "../../state/actions.svelte.ts";
import { commits } from "../../state/commits.svelte.ts";
import { edit } from "../../state/edit.svelte.ts";

export interface Saved {
  /** Whether a restart was asked for too. */
  restart: boolean;
  /** Whether what runs is the same without one. */
  harmless?: boolean;
  /** Why systemd doesn't know it yet. */
  problem?: Error;
  /** For a file from git. Its sync restarts what has to be. */
  commit?: Committed;
}

/** Saves what is being edited and locks it again. `reread` gets the new text.
 *  Undefined if it isn't written: the editor says why. */
export async function finish(unit: UnitAddress, restart: boolean, reread: () => Promise<void>): Promise<Saved | undefined> {
  if (!(await edit.save())) return;
  const { failure: problem, harmless, commit } = edit;
  if (commit) {
    // Nothing on the machine is different yet.
    commits.follow(commit);
    edit.close();
    return { restart, commit };
  }
  // First, or the old text would be shown for a moment.
  await reread().catch(() => {});
  edit.close();
  if (restart && !problem) void actions.run(unit, "restart");
  return { restart, harmless, problem };
}
