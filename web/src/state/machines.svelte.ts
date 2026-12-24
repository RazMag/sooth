import { listen, type Stream } from "../api/events.ts";
import { merge } from "../api/merge.ts";
import type { Event, Machine } from "../api/types.ts";

/** The copy of the server's model. Only the event stream writes to it. */
class Machines {
  all = $state.raw<Machine[]>([]);
  /** The connection to sooth, not to a machine. */
  link = $state<"connecting" | "open" | "lost">("connecting");
  #stream: Stream | undefined;

  start(loggedOut: () => void) {
    this.stop();
    this.#stream = listen({
      event: (event) => this.#take(event),
      lost: () => (this.link = "lost"),
      loggedOut: () => {
        this.stop();
        loggedOut();
      },
    });
  }

  /** Also forgets everything, for whoever logs in next. */
  stop() {
    this.#stream?.close();
    this.#stream = undefined;
    this.all = [];
    this.link = "connecting";
  }

  #take(event: Event) {
    if (event.type === "snapshot") {
      this.all = event.machines;
      this.link = "open";
      return;
    }
    const old = this.all.find((m) => m.id === event.machine);
    const now = old && merge(old, event);
    if (now) this.all = this.all.map((m) => (m === old ? now : m));
    // Shouldn't happen. If it does, a new snapshot puts it right.
    else this.#stream?.again();
  }
}

export const machines = new Machines();
