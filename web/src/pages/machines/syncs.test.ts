import { expect, test } from "vitest";
import type { GitSync, SyncFailure, Timer, Unit } from "../../api/types.ts";
import { syncedFolder } from "../../syncs.ts";
import { choices, outlook, syncStatus, takesKey } from "./syncs.ts";

const at = (at: string): Timer => ({
  name: "a.timer", description: "", waitsFor: [{ what: "calendar", at }], starts: "a.service", active: "active", startsAtBoot: true,
  next: null, last: null, run: null,
});
const COMMIT = { id: "a".repeat(40), subject: "One", time: 0, since: 0 };
const sync = (more: Partial<GitSync> = {}): GitSync => ({
  file: "media-sync.container", folder: "media", remote: "https://git.example.org/a", branch: "main", path: "", secret: null,
  timer: at("*-*-* *:00/5:00"), commit: COMMIT, asked: 0, failures: [], ...more,
});
const failure = (more: Partial<SyncFailure>): SyncFailure => ({ step: "check", commit: "b".repeat(40), reason: "no", since: 0, again: false, edited: [], ...more });
const unit = (active: string, syncs: string | null = "media") =>
  ({ file: "media-sync.container", syncs, state: { active, sub: "", loaded: true } }) as Unit;

test("how it is", () => {
  const word = (one: GitSync, active = "inactive") => syncStatus(one, unit(active)).word;
  expect(word(sync())).toBe("Up to date");
  expect(word(sync({ commit: null }))).toBe("Not synced yet");
  expect(word(sync({ failures: [failure({})] }))).toBe("Failed");
  expect(word(sync({ failures: [failure({})] }), "activating")).toBe("Syncing");
  expect(word(sync(), "failed")).toBe("Failed");
  expect(word(sync({ timer: { ...at("daily"), active: "inactive" } }))).toBe("Timer off");
  expect(word(sync({ timer: null }))).toBe("Up to date");
});

test("what comes next", () => {
  expect(outlook(failure({}), sync())).toBe(
    "Everything stays as it was in aaaaaaa. bbbbbbb isn't tried again by itself: push a newer commit, or press Sync now.",
  );
  const fetch = failure({ step: "fetch", commit: null, again: true });
  expect(outlook(fetch, sync())).toBe("The next sync tries again.");
  expect(outlook(fetch, sync({ timer: null }))).toBe("Sync now tries again.");
});

test("a folder in one that comes from git", () => {
  const machine = { units: [unit("inactive"), unit("active", null)] } as never;
  expect(syncedFolder(machine, "media")).toBe("media");
  expect(syncedFolder(machine, "media/tv")).toBe("media");
  expect(syncedFolder(machine, "media2")).toBeUndefined();
  expect(syncedFolder(machine, "")).toBeUndefined();
});

test("how often", () => {
  expect(choices().map(({ label }) => label)).toEqual([
    "Every 5 minutes", "Every 15 minutes", "Every hour", "Every day at 04:00", "Only when asked",
  ]);
  const first = (one: GitSync) => choices(one)[0];
  expect(first(sync())).toMatchObject({ what: "keep", label: "Every 5 minutes" });
  expect(choices(sync())).toHaveLength(5);
  expect(first(sync({ timer: null }))).toMatchObject({ what: "keep", label: "Only when asked" });
  expect(first(sync({ timer: at("Mon *-*-* 03:00:00") }))).toMatchObject({ what: "keep", label: "Every Monday at 03:00" });
  expect(choices(sync({ timer: at("Mon *-*-* 03:00:00") }))).toHaveLength(6);
});

test("which address takes a key", () => {
  for (const address of ["git@git.example.org:me/a.git", "ssh://git.example.org/a", "box:a"]) expect(takesKey(address)).toBe(true);
  expect(takesKey(" https://git.example.org/a")).toBe(false);
  for (const address of ["", "git.example.org/a", "/srv/a", "ext::sh"]) expect(takesKey(address)).toBeUndefined();
});
