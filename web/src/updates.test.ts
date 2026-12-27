import { expect, test } from "vitest";
import type { ContainerTag, ImageUpdate, ImageUpdates, Machine, Unit } from "./api/types.ts";
import { following, shortImage, summary, unwell, waiting } from "./updates.ts";

const unit = (runs: string | null, more: Partial<Unit> = {}): Unit => ({
  file: "a.container", folder: "", kind: "container", service: "a.service", image: runs, runs, imageFrom: "a.container",
  autoUpdate: null, pod: null, ports: [], onHostNetwork: false, dropIns: [], secrets: [], variables: [],
  neededVariables: [], state: null, ...more,
});

const updates = (more: Partial<ImageUpdates> = {}): ImageUpdates => ({
  timer: null, running: false, last: null, logProblem: null, checking: false, checked: 1, waiting: [], problem: null, tags: [], ...more,
});

const tag = (more: Partial<ContainerTag> = {}): ContainerTag => ({ file: "a.container", moves: false, follow: [], problem: null, ...more });
const update = (done: ImageUpdate["done"], more: Partial<ImageUpdate> = {}): ImageUpdate => ({
  service: "a.service", file: "a.container", image: "x.io/a:1", done, ...more,
});

test("a short name for an image", () => {
  expect(shortImage("docker.io/library/postgres:16")).toEqual({ name: "postgres", tag: "16" });
  expect(shortImage("registry:5000/me/app")).toEqual({ name: "app", tag: "latest" });
  expect(shortImage("quay.io/app@sha256:12")).toEqual({ name: "app", tag: null });
});

test("which group a container is in", () => {
  const group = (runs: string | null, about?: Partial<ContainerTag>, more?: Partial<Unit>) =>
    following(unit(runs, more), updates({ tags: about ? [tag(about)] : [] })).group;
  const auto = { autoUpdate: "registry" } as const;
  const follow = [{ tag: "16", newest: "16.10" }];
  expect(group("x.io/a:16.4", { follow })).toBe("stuck");
  // Nothing would come of it.
  expect(group("x.io/a:16.4", { follow }, auto)).toBe("stuck");
  expect(group("x.io/a:16", { moves: true })).toBe("manual");
  expect(group("x.io/a:16", { moves: true }, auto)).toBe("auto");
  expect(group("x.io/a:16.4", {})).toBe("other");
  expect(group("x.io/a:16.4")).toBe("other");
  for (const image of ["x.io/a", "x.io/a:latest", "x.io/a:stable"]) {
    expect(group(image)).toBe("manual");
    expect(group(image, undefined, auto)).toBe("auto");
  }
  expect(group("x.io/a@sha256:1", undefined, auto)).toBe("other");
  expect(group("localhost/a:latest")).toBe("other");
  expect(group("a:latest", undefined, { imageFrom: null })).toBe("other");
  expect(group("x.io/a:${TAG}")).toBe("other");
  expect(group(null)).toBe("other");
});

test("what isn't known is said", () => {
  const a = unit("x.io/a:16.4");
  expect(following(a).note).toBe("Not known yet.");
  expect(following(a, updates({ checking: true })).note).toBe("Not known yet.");
  expect(following(a, updates({ tags: [tag({ problem: "no such host" })] })).problem).toBe("no such host");
});

test("what a run came to", () => {
  expect(summary([])).toBe("Nothing new");
  expect(summary([update("nothing")])).toBe("Nothing new");
  expect(summary([update("failed"), update("updated"), update("updated"), update("rolledBack")])).toBe("2 updated, 1 went back, 1 failed");
});

test("only what is still true", () => {
  const machine = (one: Unit) => ({ units: [one] }) as Machine;
  const on = unit("x.io/a:1", { autoUpdate: "registry" });
  const ran = updates({ last: { at: 1, updates: [update("rolledBack")], problem: null }, waiting: [update("waiting"), update("nothing")] });
  expect(unwell(machine(on), ran)).toHaveLength(1);
  expect(waiting(machine(on), ran)).toHaveLength(1);
  for (const changed of [unit("x.io/a:1"), unit("x.io/a:2", { autoUpdate: "registry" })]) {
    expect(unwell(machine(changed), ran)).toEqual([]);
    expect(waiting(machine(changed), ran)).toEqual([]);
  }
});
