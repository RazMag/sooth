import { expect, test } from "vitest";
import type { GitTarget } from "../../api/types.ts";
import type { Way } from "../../state/commits.svelte.ts";
import { alsoFor, problems, progress } from "./shared.ts";

const on = (machine: string, folder = "web"): GitTarget => ({ machine, sync: `${folder}-sync.container`, folder });

test("who changes too", () => {
  expect(alsoFor([], "nas", "changed")).toBeUndefined();
  expect(alsoFor([on("box")], "nas", "changed")).toBe("box gets this file from the same repository, so it's changed there too.");
  expect(alsoFor([on("box"), on("vps"), on("a")], "nas", "deleted")).toBe("box, vps and a get this file from the same repository, so it's deleted there too.");
  // Another folder of the same machine.
  expect(alsoFor([on("nas", "try"), on("box")], "nas", "switched")).toMatch(/^try on nas and box get .* switched there too\.$/);
});

test("how far a commit is", () => {
  const all = [on("nas"), on("box"), on("vps"), on("laptop")];
  const ways: Record<string, Way> = { nas: { state: "there" }, vps: { state: "waits" }, laptop: { state: "away" } };
  const say = () => progress(all, ({ machine }) => ways[machine]);
  expect(say()).toBe(
    "nas has it. box is getting it… laptop is offline and doesn't have it yet. vps doesn't have it yet: press Sync now there, because no timer does it.",
  );
  ways.box = { state: "unknown", problem: new Error("no") };
  ways.vps = ways.laptop = { state: "there" };
  expect(say()).toBe("nas, vps and laptop have it.");
});

test("the same problem is told once", () => {
  const failed = (reason: string): Way => ({ state: "failed", failure: { step: "check", commit: null, reason, since: 0, again: false, edited: [] } });
  const ways: Record<string, Way> = { nas: failed("no"), box: { state: "there" }, vps: failed("no"), laptop: { state: "unknown", problem: new Error("no") } };
  const all = [on("nas"), on("box"), on("vps"), on("vps", "try"), on("laptop")];
  expect(problems(all, ({ machine }) => ways[machine])).toEqual([
    { known: true, text: "no", names: ["nas", "web on vps", "try on vps"], machines: ["nas", "vps"] },
    { known: false, text: "no", names: ["laptop"], machines: ["laptop"] },
  ]);
});
