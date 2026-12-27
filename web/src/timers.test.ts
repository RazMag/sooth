import { expect, test } from "vitest";
import type { Timer, TimerWhen } from "./api/types.ts";
import { inTurn, schedule, timerStatus, until } from "./timers.ts";

const timer = (more: Partial<Timer> = {}): Timer => ({
  name: "a.timer", description: "", waitsFor: [], starts: "a.service", active: "active", startsAtBoot: true,
  next: 1, last: null, run: { active: "inactive", result: "success" }, ...more,
});

test("how a timer is", () => {
  const word = (more: Partial<Timer>) => timerStatus(timer(more)).word;
  expect(word({})).toBe("Waiting");
  expect(word({ active: "inactive", next: null })).toBe("Off");
  expect(word({ next: null })).toBe("Finished");
  expect(word({ run: { active: "activating", result: "success" } })).toBe("Running");
  expect(word({ run: { active: "failed", result: "exit-code" } })).toBe("Failed");
  // With Restart= or after a reset there may only be the result.
  expect(word({ run: { active: "inactive", result: "timeout" } })).toBe("Failed");
  expect(word({ run: null })).toBe("Waiting");
});

test("in the order they run", () => {
  const all = [
    timer({ name: "off", active: "inactive", next: null }),
    timer({ name: "later", next: 9 }),
    timer({ name: "failed", next: 20, run: { active: "failed", result: "exit-code" } }),
    timer({ name: "soon", next: 2 }),
    timer({ name: "elapsed", next: null }),
  ];
  expect(inTurn(all).map(({ name }) => name)).toEqual(["failed", "soon", "later", "elapsed", "off"]);
});

test("when, in words", () => {
  const minute = 60_000;
  const cases = [[-5, "now"], [0, "now"], [0.5, "in 1 min"], [59, "in 59 min"], [60, "in 1 h"], [47 * 60, "in 47 h"], [48 * 60, "in 2 days"]] as const;
  for (const [minutes, words] of cases) expect(until(minutes * minute, 0)).toBe(words);
});

test("what they wait for", () => {
  const at = (at: string): TimerWhen => ({ what: "calendar", at });
  const cases = {
    "*-*-* 00:00:00": "Every day at 00:00",
    "Mon *-*-* 03:30:00": "Every Monday at 03:30",
    "*-*-* *:00:00": "Every hour",
    "*-*-* *:15:00": "Every hour at :15",
    "*-*-* *:00/5:00": "Every 5 minutes",
    // Not every 7 minutes: it begins anew each hour.
    "*-*-* *:00/7:00": "*-*-* *:00/7:00",
    "Mon *-*-* *:00:00": "Mon *-*-* *:00:00",
    "Mon..Fri *-*-* 03:00:00": "Mon..Fri *-*-* 03:00:00",
    "*-*-01 00:00:00": "*-*-01 00:00:00",
    "*-*-* 00:00:00 UTC": "*-*-* 00:00:00 UTC",
  };
  for (const [given, words] of Object.entries(cases)) expect(schedule([at(given)])).toBe(words);
  const after = (seconds: number, since: "boot" | "began") => ({ what: "after", seconds, since }) as const;
  expect(schedule([after(60, "boot"), after(5400, "began")])).toBe("1 minute after the machine starts, or 90 minutes after it last started");
  expect(schedule([])).toBe("");
});
