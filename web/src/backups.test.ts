import { expect, test } from "vitest";
import type { Machine, Unit } from "./api/types.ts";
import { doing, downWith, failure, type Job, meaning, stoppedFor } from "./backups.ts";

const job = (more: Partial<Job>): Job => ({ id: 1, machine: "nas", volume: "db", what: "backUp", stopped: false, over: false, ...more });
const unit = (file: string, active: string, volumes: string[], kind = "container") =>
  ({ file, kind, volumes, state: { active, sub: active === "active" ? "running" : "dead", loaded: true } }) as Unit;

test("only who is up and uses it is stopped", () => {
  const units = [
    unit("db.volume", "active", ["db"], "volume"),
    unit("db.container", "active", ["db"]),
    unit("down.container", "inactive", ["db"]),
    unit("other.container", "active", ["else"]),
    unit("app.pod", "active", ["db", "else"], "pod"),
  ];
  expect(stoppedFor({ units } as Machine, ["db"]).map(({ file }) => file)).toEqual(["db.container", "app.pod"]);
  units.push(unit("broken.container", "failed", ["db"]));
  expect(downWith({ units } as Machine, "db").map(({ file }) => file)).toEqual(["down.container", "broken.container"]);
});

test("a restore never sounds like a backup", () => {
  expect(doing(job({}))).toBe("Checking…");
  expect(doing(job({ step: "copying", what: "restore" }))).toBe("Copying…");
  expect(doing(job({ step: "restoring", what: "restore" }))).toBe("Restoring…");
  expect(failure(job({ after: "asBefore" }))).toBe("db wasn't backed up");
  expect(failure(job({ after: "asBefore", what: "restore" }))).toBe("db wasn't restored");
  expect(failure(job({ after: "notWhole", what: "restore" }))).toBe("db isn't whole");
});

test("what a failure means depends on what was stopped", () => {
  expect(meaning(job({ after: "asBefore" }))).toMatch(/^Nothing was stopped/);
  expect(meaning(job({ after: "asBefore", stopped: true }))).toMatch(/started again/);
  expect(meaning(job({ after: "notWhole", what: "restore", stopped: true }))).toMatch(/stays stopped/);
});
