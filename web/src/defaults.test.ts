import { expect, test } from "vitest";
import type { Kind, MachineDefault, Unit } from "./api/types.ts";
import { audience, defaultPath, inOrder, isAlert, later, reach, reached } from "./defaults.ts";

const unit = (file: string, ...dropIns: string[]) => ({ file, kind: file.split(".")[1], dropIns }) as Unit;
const about = (path: string, kind: Kind = "container", beginning = "") =>
  ({ path, kind, beginning, text: "", hash: "", problems: [] }) satisfies MachineDefault;

const LIMITS = "container.d/limits.conf";
const units = [
  unit("a.container", LIMITS),
  unit("web-api.container", LIMITS, "web-.container.d/log.conf"),
  unit("own.container", "own.container.d/limits.conf"),
  unit("a.pod"),
];

test("who gets it", () => {
  const { on, not } = reach(units, about(LIMITS));
  expect([on, not].map((all) => all.map(({ file }) => file))).toEqual([["a.container", "web-api.container"], ["own.container"]]);
  expect(reached(units, about(LIMITS))).toBe(
    "Applies to a and web-api. Not to own: another limits.conf takes its place there.",
  );
  expect(reached(units, about("web-.container.d/log.conf", "container", "web-"))).toBe("Applies to web-api.");
  expect(reached(units, about("pod.d/x.conf", "pod"))).toBe("Not to a: another x.conf takes its place there.");
  expect(reached(units, about("volume.d/x.conf", "volume"))).toBe("There is none so far.");
  expect(audience(about("m/web-.pod.d/x.conf", "pod", "web-"))).toBe("every pod whose name begins with web-");
});

test("those for alerts", () => {
  const paths = ["pod.d/50-sooth-alert.conf", "pod.d/alert.conf", "web-.pod.d/50-sooth-alert.conf", "m/pod.d/50-sooth-alert.conf"];
  expect(paths.map((path) => isAlert({ path }))).toEqual([true, false, false, false]);
});

test("in podman's order, kind by kind", () => {
  const all = [about("volume.d/a.conf", "volume"), about("container.d/b.conf"), about("m/web-.container.d/a.conf")];
  expect(inOrder(all).map(({ path }) => path)).toEqual(["m/web-.container.d/a.conf", "container.d/b.conf", "volume.d/a.conf"]);
});

test("the file of a new one", () => {
  expect(defaultPath("pod", " log.conf ")).toBe("pod.d/log.conf");
  expect(later("container")).toBeUndefined();
  expect(later("volume")).toContain("new volumes");
});
