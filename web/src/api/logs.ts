// A unit's log, followed live. No Svelte here.

import { unitPath } from "./client.ts";
import type { LogEvent, LogLine } from "./types.ts";

const RETRY = 2_000;

export interface LogListener {
  /** A connection is there. The lines begin with the past again, so they replace all before. */
  begin(): void;
  lines(lines: LogLine[]): void;
  /** It's over, and isn't tried again by itself. */
  failed(message: string): void;
}

/** Returns what ends it. */
export function followLog(machine: string, file: string, to: LogListener): () => void {
  let source: EventSource;
  let retry: ReturnType<typeof setTimeout> | undefined;

  function close() {
    source.close();
    clearTimeout(retry);
  }

  function open() {
    const current = new EventSource(`${unitPath(machine, file)}/logs`);
    source = current;
    current.onopen = () => to.begin();
    current.onmessage = (message) => {
      const event = JSON.parse(message.data) as LogEvent;
      if (event.type === "lines") return to.lines(event.lines);
      // The browser would open it again.
      close();
      to.failed(event.message);
    };
    current.onerror = () => {
      // Otherwise the browser is trying again by itself. Whether the login is
      // over is for the other stream to find out.
      if (current.readyState === EventSource.CLOSED) retry = setTimeout(open, RETRY);
    };
  }

  open();
  return close;
}
