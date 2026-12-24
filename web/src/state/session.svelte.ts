import { isLoggedIn, logOut, Problem } from "../api/client.ts";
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
    machines.start(() => (this.state = "out"));
  }

  async end() {
    try {
      await logOut();
    } catch (e) {
      // Already over is fine too.
      if (!(e instanceof Problem) || e.code !== "notLoggedIn") throw e;
    }
    machines.stop();
    this.state = "out";
  }
}

export const session = new Session();
