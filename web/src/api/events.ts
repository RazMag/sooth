// The event stream, kept open. No Svelte here.

import { isLoggedIn } from "./client.ts";
import type { Event } from "./types.ts";

const RETRY = 2_000;
/** After a pause this long the connection may be dead without anyone noticing. */
const ASLEEP = 60_000;

export interface Listener {
  event(event: Event): void;
  /** The connection broke. It's already being tried again. */
  lost(): void;
  /** The login is over, and so is this stream. */
  loggedOut(): void;
}

export interface Stream {
  /** Begins again with a snapshot. */
  again(): void;
  close(): void;
}

export function listen(to: Listener): Stream {
  let source: EventSource | undefined;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let closed = false;
  let hiddenSince: number | undefined;

  function stop() {
    source?.close();
    clearTimeout(retry);
  }

  function close() {
    closed = true;
    stop();
    document.removeEventListener("visibilitychange", woke);
  }

  function open() {
    stop();
    if (closed) return;
    const current = new EventSource("/api/events");
    source = current;
    current.onmessage = (message) => to.event(JSON.parse(message.data) as Event);
    current.onerror = async () => {
      to.lost();
      // Otherwise the browser is trying again by itself.
      if (current.readyState !== EventSource.CLOSED) return;
      const known = await isLoggedIn().catch(() => true);
      if (closed || source !== current) return;
      if (known) {
        retry = setTimeout(open, RETRY);
      } else {
        close();
        to.loggedOut();
      }
    };
  }

  function woke() {
    if (document.hidden) {
      hiddenSince = Date.now();
    } else if (hiddenSince !== undefined && Date.now() - hiddenSince > ASLEEP) {
      open();
    }
  }

  document.addEventListener("visibilitychange", woke);
  open();
  return { again: open, close };
}
