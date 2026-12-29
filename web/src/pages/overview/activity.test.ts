import { expect, test } from "vitest";
import type { Happening } from "../../api/types.ts";
import { type Entry, more, told, what } from "./activity.ts";

const MINUTE = 60_000;
const entry = (name: string, what: Happening, minutes: number, extra: Partial<Entry> = {}): Entry => ({
  machine: "nas", name: `${name}.container`, what, at: minutes * MINUTE, times: 1, again: false, detail: null, ...extra,
});
const names = (entries: Entry[]) => told(entries).map(({ all }) => all.map(({ name }) => name.replace(".container", "")).join(" "));

test("many that start together are one line", () => {
  const boot = ["a", "b", "c"].map((name, i) => entry(name, "started", 100 + i / 10));
  expect(names([entry("x", "started", 50), ...boot, entry("y", "failed", 100)])).toEqual(["c b a", "y", "x"]);
  expect(names(boot.slice(1))).toEqual(["c", "b"]);
  // Not those of another machine, nor what else happened.
  expect(names([boot[0]!, boot[1]!, { ...boot[2]!, machine: "pi" }])).toEqual(["c", "b", "a"]);
  // Nor one alone.
  expect(names([1, 2, 3].map((i) => entry("a", "started", 100 + i / 10)))).toEqual(["a", "a", "a"]);
});

test("what happened in words", () => {
  expect(what(entry("a", "failed", 0, { times: 12, again: true }))).toBe("failed 12 times and was started again");
  expect(what(entry("a", "finished", 0, { times: 2 }))).toBe("finished its work twice");
  expect(what(entry("a", "stopped", 0), true)).toBe("were stopped");
  expect(what(entry("a", "synced", 0, { detail: "Add a player" }))).toBe("synced: Add a player");
  expect(more(entry("a", "failed", 0, { detail: "oom-kill" }))).toMatch(/memory/);
  expect(more(entry("a", "failed", 0, { detail: "protocol" }))).toBe("Systemd says: protocol.");
  expect(more(entry("a", "updated", 0, { detail: "docker.io/x:1" }))).toBe("docker.io/x:1");
});
