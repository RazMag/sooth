// The lines of a log, by the run of the service they are from.

import type { LogLine } from "./api/types.ts";

/** With a number, so that the page can tell equal lines apart. */
export interface Line extends LogLine {
  id: number;
}

export interface Run {
  key: string;
  lines: Line[];
}

/** More than anyone reads, and few enough to draw. */
const KEPT = 2_000;

// Colours and other things for a terminal.
const ESCAPES = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[@-Z\\^_])/g;

export const plain = (text: string): string => text.replace(ESCAPES, "");

export function append(lines: Line[], more: LogLine[]): Line[] {
  const next = (lines.at(-1)?.id ?? -1) + 1;
  const added = more.map((line, i) => ({
    ...line,
    id: next + i,
    message: plain(line.message),
  }));
  return [...lines, ...added].slice(-KEPT);
}

/**
 * In the order they began. The last one is the latest, even if an earlier one
 * still had something to say after it began.
 */
export function runs(lines: Line[]): Run[] {
  const all = new Map<string, Run>();
  let current = "";
  for (const line of lines) {
    // One that doesn't say belongs to whatever was running.
    const key = line.run ?? current;
    const run = all.get(key);
    if (run) {
      run.lines.push(line);
    } else {
      all.set(key, { key, lines: [line] });
      current = key;
    }
  }
  return [...all.values()];
}
