import { expect, test } from "vitest";
import { merge } from "./merge.ts";
import type { Machine, Unit, Update } from "./types.ts";

const unit = (file: string, sub: string): Unit => ({
  file,
  folder: "",
  kind: "container",
  service: file.replace(".container", ".service"),
  image: null, runs: null, imageFrom: null, autoUpdate: null, pod: null, ports: [],
  dropIns: [],
  secrets: [],
  variables: [],
  neededVariables: [], syncs: null, volumes: [],
  onHostNetwork: false,
  state: { loaded: true, active: "active", sub },
});

const machine: Machine = {
  id: "local",
  ssh: null,
  rev: 4,
  link: { state: "online" },
  facts: null,
  units: [unit("a.container", "running"), unit("b.container", "running")],
  folder: { folders: [], empty: [], dropIns: [], notText: [], ignored: [] },
  supplies: null,
};

const update: Update = { machine: "local", since: 4, rev: 5, units: [], removed: [] };

test("only what an update names changes", () => {
  const now = merge(machine, {
    ...update,
    units: [unit("b.container", "exited"), unit("c.container", "running")],
    removed: ["a.container"],
  });
  expect(now?.rev).toBe(5);
  expect(now?.units.map((u) => [u.file, u.state?.sub])).toEqual([
    ["b.container", "exited"],
    ["c.container", "running"],
  ]);
  expect(now?.link).toEqual(machine.link);
  expect(machine.units).toHaveLength(2);
});

test("secrets, logins and variables come together", () => {
  const supplies = { secrets: [], volumes: [], problem: null, logins: [], variables: [] };
  const now = merge(machine, { ...update, supplies })!;
  expect(now.supplies).toEqual(supplies);
  expect(merge(now, { ...update, since: 5, rev: 6 })?.supplies).toEqual(supplies);
});

test("an update for another state is refused", () => {
  expect(merge(machine, { ...update, since: 3 })).toBeNull();
});
