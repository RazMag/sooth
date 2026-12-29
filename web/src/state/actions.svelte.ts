import { SvelteMap } from "svelte/reactivity";
import { act, actOnAll, Problem } from "../api/client.ts";
import type { Action } from "../api/types.ts";
import { type UnitAddress, unitHref } from "../router.svelte.ts";
import { DOING, DONE } from "../status.ts";

export interface Failure {
  action: Action;
  problem: Error;
}

interface Running {
  action: Action;
}

/** The last action on several units. */
export interface Batch {
  action: Action;
  total: number;
  worked: number;
  failed: number;
  over: boolean;
  /** Why some or all of them couldn't be asked. */
  problem?: Error;
}

/** How far it is, in words. */
export function progress(batch: Batch): string {
  if (!batch.over) return `${DOING[batch.action]} ${batch.worked + batch.failed} of ${batch.total} done`;
  const parts = [
    batch.worked > 0 && `${DONE[batch.action]} ${batch.worked}`,
    batch.failed > 0 && `${batch.failed} failed`,
  ];
  return parts.filter(Boolean).join(", ");
}

/** What was asked of units on this page, until it's over. What became of a unit
 *  is in `machines`, and nowhere else. */
class Actions {
  readonly #running = new SvelteMap<string, Running>();
  readonly #failures = new SvelteMap<string, Failure>();

  batch = $state.raw<Batch>();

  running(unit: UnitAddress): Action | undefined {
    return this.#running.get(unitHref(unit))?.action;
  }

  /** Why the last one didn't work. */
  failure(unit: UnitAddress): Failure | undefined {
    return this.#failures.get(unitHref(unit));
  }

  /** The unit did what was asked and then failed. Where it says why it failed, that's enough. */
  failedItself(unit: UnitAddress): boolean {
    const problem = this.failure(unit)?.problem;
    return problem instanceof Problem && problem.code === "unitFailed";
  }

  dismiss(unit: UnitAddress) {
    this.#failures.delete(unitHref(unit));
  }

  async run(unit: UnitAddress, action: Action) {
    const mine = this.#begin(unit, action);
    let problem: Error | undefined;
    try {
      await act(unit.machine, unit.file, action);
    } catch (e) {
      problem = e as Error;
    }
    this.#end(unit, mine, problem);
  }

  /** The same for several at once. */
  async runAll(units: UnitAddress[], action: Action) {
    const left = new Map(units.map((unit) => [unitHref(unit), { unit, mine: this.#begin(unit, action) }]));
    const batch: Batch = $state({ action, total: units.length, worked: 0, failed: 0, over: false });
    this.batch = batch;
    try {
      for await (const { unit, problem } of actOnAll(units, action)) {
        const key = unitHref(unit);
        const mine = left.get(key)?.mine;
        if (!mine) continue;
        left.delete(key);
        if (problem) batch.failed++;
        else batch.worked++;
        this.#end(unit, mine, problem ? new Problem(problem.code, problem.message) : undefined);
      }
      if (left.size > 0) {
        batch.problem = new Problem("noAnswer", "The connection to sooth was lost. What was begun is still carried out.");
      }
    } catch (e) {
      batch.problem = e as Error;
    }
    // How these went is in the list, if anywhere.
    for (const { unit, mine } of left.values()) this.#end(unit, mine);
    batch.over = true;
  }

  #begin(unit: UnitAddress, action: Action): Running {
    const mine = { action };
    this.#running.set(unitHref(unit), mine);
    this.#failures.delete(unitHref(unit));
    return mine;
  }

  #end(unit: UnitAddress, mine: Running, problem?: Error) {
    const key = unitHref(unit);
    // Another one has taken its place, or nobody is logged in any more.
    if (this.#running.get(key) !== mine) return;
    this.#running.delete(key);
    const over = problem instanceof Problem && problem.code === "notLoggedIn";
    if (problem && !over) this.#failures.set(key, { action: mine.action, problem });
  }

  forget() {
    this.#running.clear();
    this.#failures.clear();
    this.batch = undefined;
  }
}

export const actions = new Actions();
