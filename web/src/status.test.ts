import { expect, test } from "vitest";
import type { ActiveState, Machine, Unit } from "./api/types.ts";
import { folders } from "./pages/apps/folders.ts";
import { ago, allowed, counts, statusOf } from "./status.ts";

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
  image: null,
  state: state("active", "running"),
});

const machine = (id: string, units: Unit[], link: Machine["link"]): Machine => ({
  id,
  rev: 1,
  link,
  facts: null,
  units,
  folder: { folders: [], dropIns: [], notText: [], ignored: [] },
});

const online = { state: "online" } as const;
const offline = { state: "offline", since: 0, problem: "other", message: "" } as const;

test("folders by name, then machine, and those in none last", () => {
  const all = folders([
    machine("nas", [unit("x.container", ""), unit("b10.container", "media")], online),
    machine("local", [unit("a.container", "media"), unit("a.volume", "data", "volume")], online),
  ]);
  expect(all.map((f) => f.key)).toEqual(["local/media", "nas/media", "nas/"]);
});

test("a name comes before longer ones that begin with it", () => {
  const files = ["app-db.container", "app.container", "app2.container", "app.kube"];
  const units = files.map((file) => unit(file, "", file.endsWith("kube") ? "kube" : "container"));
  const [folder] = folders([machine("nas", units, online)]);
  const names = folder!.units.map((u) => u.file.split(".")[0]);
  expect(names).toEqual(["app", "app", "app-db", "app2"]);
});

test("what an offline machine last said isn't counted", () => {
  const units = [unit("a.container", "")];
  expect(counts([machine("a", units, online), machine("b", units, offline)]).running).toBe(1);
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
