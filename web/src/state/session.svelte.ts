import { commits } from "./commits.svelte.ts";
import { isLoggedIn, logOut, Problem } from "../api/client.ts";
import { actions } from "./actions.svelte.ts";
import { jobs } from "./backups.svelte.ts";
import { syncRuns } from "./syncs.svelte.ts";
import { renewing } from "./renewing.svelte.ts";
import { switching } from "./switching.svelte.ts";
import { edit } from "./edit.svelte.ts";
import { machines } from "./machines.svelte.ts";

class Session {
  state = $state<"checking" | "in" | "out">("checking");

  async check() {
    // If sooth can't be reached, the stream keeps trying and says so.
    if (await isLoggedIn().catch(() => true)) this.begin();
    else this.state = "out";
  }

  begin() {
    this.state = "in";
    machines.start(() => this.#over());
  }

  async end() {
    try {
      await logOut();
    } catch (e) {
      // Already over is fine too.
      if (!(e instanceof Problem) || e.code !== "notLoggedIn") throw e;
    }
    machines.stop();
    edit.close();
    this.#over();
  }

  #over() {
    actions.forget();
    switching.forget();
    renewing.forget();
    jobs.forget();
    syncRuns.forget();
    commits.forget();
    this.state = "out";
  }
}

export const session = new Session();
