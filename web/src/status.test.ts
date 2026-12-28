import { expect, test } from "vitest";
import type { ActiveState, Machine, Unit } from "./api/types.ts";
import { ago, allowed, counts, health, isTrouble, running, statusOf } from "./status.ts";

const state = (active: ActiveState, sub: string, loaded = true) => ({ loaded, active, sub });

test("states in words", () => {
  const cases = [
    [state("active", "running"), "Running"],
    [state("active", "exited"), "Finished"],
    [state("activating", "auto-restart"), "Restarting"],
    [state("activating", "start-pre"), "Starting"],
    [state("inactive", "dead"), "Stopped"],
    [state("inactive", "dead", false), "Not loaded"],
    [state("failed", "failed"), "Failed"],
    [null, "Unknown"],
  ] as const;
  for (const [given, word] of cases) expect(statusOf(given).word).toBe(word);
});

test("a volume doesn't run", () => {
  expect(statusOf(state("active", "exited"), "volume").word).toBe("Ready");
  expect(statusOf(state("inactive", "dead"), "network").word).toBe("Not started");
  expect(statusOf(state("inactive", "dead"), "pod").word).toBe("Stopped");
});

test("what can be done with a unit", () => {
  const cases = [
    [state("active", "running"), ["restart", "stop"]],
    [state("active", "running", false), ["stop"]],
    [state("activating", "start"), ["stop"]],
    [state("activating", "auto-restart"), ["restart", "stop"]],
    [state("deactivating", "stop-sigterm"), []],
    [state("inactive", "dead"), ["start"]],
    [state("inactive", "dead", false), []],
    [state("failed", "failed"), ["restart"]],
    [null, []],
  ] as const;
  for (const [given, expected] of cases) expect(allowed(given)).toEqual(expected);
});

const unit = (file: string, folder: string, kind: Unit["kind"] = "container"): Unit => ({
  file,
  folder,
  kind,
  service: "",
  image: null, runs: null, imageFrom: null, autoUpdate: null,
  pod: null,
  ports: [],
  dropIns: [],
  secrets: [],
  variables: [],
  neededVariables: [], syncs: null, volumes: [], onHostNetwork: false,
  state: state("active", "running"),
});

const machine = (id: string, units: Unit[], link: Machine["link"]): Machine => ({
  id,
  ssh: null,
  rev: 1,
  link,
  facts: null,
  units,
  folder: { folders: [], empty: [], dropIns: [], notText: [], ignored: [] },
  supplies: null,
});

const online = { state: "online" } as const;
const offline = { state: "offline", since: 0, problem: "other", message: "" } as const;

test("what an offline machine last said isn't counted", () => {
  const units = [unit("a.container", "")];
  expect(counts([machine("a", units, online), machine("b", units, offline)]).running).toBe(1);
  const failed = { ...units[0]!, state: state("failed", "failed") };
  expect(isTrouble(machine("a", [], online), failed)).toBe(true);
  expect(isTrouble(machine("b", [], offline), failed)).toBe(false);
});

test("what a machine needs", () => {
  const facts = { hostname: "nas", user: "me", system: "", podman: "5.4.2", systemd: "257", generator: true, linger: true, selinux: false };
  const wrong = (more: object) => health({ ...facts, ...more }).filter(({ ok }) => !ok);
  expect(wrong({})).toEqual([]);
  expect(wrong({ linger: false })).toMatchObject([{ word: "Off", can: "linger" }]);
  expect(wrong({ podman: null, generator: false }).map(({ word }) => word)).toEqual(["Not installed", "Missing"]);
});

test("what runs on a machine", () => {
  const units = [unit("a.container", ""), { ...unit("b.container", ""), state: state("inactive", "dead") }];
  expect(running(machine("a", units, online))).toBe("1 of 2 running");
  expect(running(machine("a", units, offline))).toBe("2 containers");
  expect(running(machine("a", [unit("a.volume", "", "volume")], online))).toBe("No containers");
});

test("how long ago", () => {
  const now = Date.UTC(2026, 0, 20, 12);
  const minute = 60_000;
  expect(ago(now - 10_000, now)).toBe("just now");
  expect(ago(now + minute, now)).toBe("just now");
  expect(ago(now - 10 * minute, now)).toBe("10 min ago");
  expect(ago(now - 26 * 60 * minute, now)).toBe("1 day ago");
  expect(ago(now - 10 * 24 * 60 * minute, now)).toBe("10 Jan");
});
