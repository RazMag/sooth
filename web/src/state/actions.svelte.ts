import { SvelteMap } from "svelte/reactivity";
import { act, Problem } from "../api/client.ts";
import type { Action } from "../api/types.ts";
import { type UnitAddress, unitHref } from "../router.svelte.ts";

export interface Failure {
  action: Action;
  problem: Error;
}

/** What was asked of units on this page, until it's over. What became of a unit
 *  is in `machines`, and nowhere else. */
class Actions {
  readonly #running = new SvelteMap<string, { action: Action }>();
  readonly #failures = new SvelteMap<string, Failure>();

  running(unit: UnitAddress): Action | undefined {
    return this.#running.get(unitHref(unit))?.action;
  }

  /** Why the last one didn't work. */
  failure(unit: UnitAddress): Failure | undefined {
    return this.#failures.get(unitHref(unit));
  }

  dismiss(unit: UnitAddress) {
    this.#failures.delete(unitHref(unit));
  }

  async run(unit: UnitAddress, action: Action) {
    const key = unitHref(unit);
    const mine = { action };
    this.#running.set(key, mine);
    this.#failures.delete(key);
    let problem: Error | undefined;
    try {
      await act(unit.machine, unit.file, action);
    } catch (e) {
      problem = e as Error;
    }
    // Another one has taken its place, or nobody is logged in any more.
    if (this.#running.get(key) !== mine) return;
    this.#running.delete(key);
    const over = problem instanceof Problem && problem.code === "notLoggedIn";
    if (problem && !over) this.#failures.set(key, { action, problem });
  }

  forget() {
    this.#running.clear();
    this.#failures.clear();
  }
}

export const actions = new Actions();
