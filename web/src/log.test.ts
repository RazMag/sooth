import { expect, test } from "vitest";
import type { LogLine } from "./api/types.ts";
import { append, runs } from "./log.ts";

const line = (message: string, run: string | null = "r1"): LogLine => ({
  time: 0,
  program: "web",
  run,
  message,
});

test("lines by run", () => {
  const lines = append([], [
    line("a"),
    line("b", "r2"),
    line("a's last word"),
    line("whose?", null),
    line("c", "r2"),
  ]);
  const found = runs(lines).map((run) => [run.key, run.lines.map((l) => l.message)]);
  expect(found).toEqual([
    ["r1", ["a", "a's last word"]],
    ["r2", ["b", "whose?", "c"]],
  ]);
  expect(runs([])).toEqual([]);
});

test("colours for a terminal are left out", () => {
  const text = "\x1b[1;32mok\x1b[0m [1] \x1b]8;;http://x\x07link\x1b]8;;\x07";
  expect(append([], [line(text)])[0]?.message).toBe("ok [1] link");
});

test("only the end is kept, and numbers go on", () => {
  let lines = append([], Array.from({ length: 1_999 }, () => line("old")));
  lines = append(lines, [line("x"), line("y")]);
  expect(lines).toHaveLength(2_000);
  expect(lines.at(-1)).toMatchObject({ id: 2_000, message: "y" });
  expect(new Set(lines.map((l) => l.id)).size).toBe(2_000);
});
