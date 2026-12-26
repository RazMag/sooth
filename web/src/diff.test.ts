import { expect, test } from "vitest";
import { diff, type DiffLine, shorten, summary } from "./diff.ts";

const SIGNS = { same: " ", added: "+", removed: "-" };
const show = (lines: DiffLine[]) => lines.map((l) => SIGNS[l.kind] + l.text + (l.open ? "$" : ""));

test("what differs", () => {
  expect(show(diff("a\nb\nc\n", "a\nx\nc\nd\n"))).toEqual([" a", "-b", "+x", " c", "+d"]);
  expect(show(diff("a\nb\n", "a\nb\n"))).toEqual([" a", " b"]);
  expect(show(diff("", "a\n"))).toEqual(["+a"]);
  expect(show(diff("a\n", ""))).toEqual(["-a"]);
  expect(show(diff("a\na\nb\n", "a\nb\n"))).toEqual([" a", "-a", " b"]);
  // A blank line at the end, and a line break that is missing there.
  expect(show(diff("a\n", "a\n\n"))).toEqual([" a", "+"]);
  expect(show(diff("a\n", "a"))).toEqual(["-a", "+a$"]);
});

test("both texts can be put together again from it", () => {
  let seed = 7;
  const random = (below: number) => (seed = (seed * 48_271) % 2_147_483_647) % below;
  const text = () => Array.from({ length: random(9) }, () => "abc"[random(3)] + "\n").join("");
  for (let i = 0; i < 500; i++) {
    const [before, after] = [text(), text()];
    const lines = diff(before, after);
    const without = (kind: string) =>
      lines.filter((l) => l.kind !== kind).map((l) => `${l.text}\n`).join("");
    expect(without("added")).toBe(before);
    expect(without("removed")).toBe(after);
    const numbers = lines.flatMap((l) => l.after ?? []);
    expect(numbers).toEqual(numbers.map((_, at) => at + 1));
  }
});

test("a large one is still quick", () => {
  const text = (what: string) => Array.from({ length: 5_000 }, (_, i) => `${what}${i}\n`).join("");
  const lines = diff(`a\n${text("x")}b\n`, `a\n${text("y")}b\n`);
  expect(summary(lines)).toBe("5000 lines added, 5000 removed");
  expect(lines.at(-1)!.kind).toBe("same");
});

test("only what is near a change is shown", () => {
  const before = Array.from({ length: 20 }, (_, i) => `${i}\n`).join("");
  const shown = shorten(diff(before, before.replace("10\n", "x\n")), 2);
  expect(shown.map((l) => (typeof l === "number" ? l : l.text))).toEqual(
    [8, "8", "9", "10", "x", "11", "12", 7],
  );
  expect(summary(diff("a\n", "a\nb\n"))).toBe("1 line added");
});
