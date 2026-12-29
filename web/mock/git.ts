// The repositories of `just mock`. Their files are those of the machines, with a made-up past.
//
// - `monitoring` can't be pushed to until sooth gets a login of its own.
// - `apps/notes` is on a server that can't be reached.
// - `infra/internal/registry.container` has a newer version than the machine.
// - Someone else is quicker the first time that `infra/proxy.container` is committed.
// - `infra/proxy.network` is committed, but then its container doesn't start.
// - In `sites` someone has edited a file on the machine.
// - `shared` is on several machines, and one of them is offline. In `trouble` another one has no timer.

import { createHash, randomBytes } from "node:crypto";
import type { Brought, GitAccess, GitChange, LocalEdit, SetGitAccess } from "../src/api/types.ts";
import type { MockSync } from "./data.ts";

const HOUR = 3_600_000;
const id = () => randomBytes(20).toString("hex");
export const hashOf = (text: string) => createHash("sha256").update(text).digest("hex");

/** Those that are only on the machine. */
const UNTRACKED = /-local\.env$/;

interface Version {
  id: string;
  time: number;
  author: string;
  subject: string;
  text: string | null;
  there: boolean;
}

export class Repos {
  readonly #files = new Map<string, Version[]>();
  readonly #logins = new Map<string, "key" | "token">();
  readonly #coming = new Map<string, Promise<Brought | undefined>>();
  #meddled = false;

  /** Of a file by its path in the quadlet folder. `now` is what the machine has. */
  versions(machine: string, path: string, now: string | null): Version[] {
    const key = `${machine}/${path}`;
    const there = this.#files.get(key);
    if (there) return there;
    const all: Version[] = [];
    const add = (hours: number, subject: string, text: string, there = true, author = "me") =>
      all.unshift({ id: id(), time: Date.now() - hours * HOUR, author, subject, text, there });
    if (now !== null && !UNTRACKED.test(path)) {
      const committed = path === "sites/blog.container" ? now.replace(/^Memory=.*\n/m, "") : now;
      const first = committed.replace(/^(Image=.*:).*$/m, "$1latest").replace(/\n\[Install\][^]*$/, "");
      if (first !== committed) add(2_400, "First version", first);
      add(700, first === committed ? "First version" : "Pin the version, start after a reboot", committed);
      if (path.endsWith("/registry.container")) {
        add(0.3, "Let the registry delete images", committed.replace(/^Image=.*$/m, "$&\nEnvironment=REGISTRY_STORAGE_DELETE_ENABLED=true"), false, "someone else");
      }
    }
    this.#files.set(key, all);
    return all;
  }

  tip(machine: string, path: string, now: string | null): string | null {
    return this.versions(machine, path, now)[0]?.text ?? null;
  }

  history(machine: string, path: string, now: string | null): GitChange[] {
    const all = this.versions(machine, path, now);
    return all.map(({ text, ...change }, i) => ({ ...change, before: all[i + 1]?.text ?? null, after: text }));
  }

  /** Why a push doesn't work, or why nothing does. */
  problem(sync: MockSync): { message: string; reached: boolean } | undefined {
    const host = /gone[\w.-]*/.exec(sync.remote)?.[0];
    if (host) {
      return {
        reached: false,
        message: `git fetch failed: ssh: connect to host ${host} port 22: No route to host\nfatal: Could not read from remote repository.`,
      };
    }
    if (sync.folder === "monitoring" && !this.#logins.has(sync.remote)) {
      return {
        reached: true,
        message: `git push failed: fatal: could not read Username for 'https://git.example.org': terminal prompts disabled`,
      };
    }
    return undefined;
  }

  access(sync: MockSync): GitAccess {
    const own = this.#logins.get(sync.remote);
    const bySsh = !sync.remote.startsWith("https://");
    const half = createHash("sha256").update(sync.remote).digest("base64").replace(/=/g, "");
    return {
      remote: sync.remote,
      bySsh,
      publicKey: own === "key" ? `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI${half} sooth` : null,
      token: own === "token",
      problem: this.problem(sync)?.message ?? null,
    };
  }

  setAccess(sync: MockSync, { login }: SetGitAccess) {
    if (login === "users") this.#logins.delete(sync.remote);
    else this.#logins.set(sync.remote, login);
  }

  /** What someone else has pushed just before. */
  meddle(machine: string, path: string, now: string | null): string | undefined {
    if (this.#meddled || path !== "infra/proxy.container") return undefined;
    this.#meddled = true;
    const all = this.versions(machine, path, now);
    const text = `# Added by someone else.\n${all[0]!.text}`;
    all.unshift({ id: id(), time: Date.now(), author: "someone else", subject: "Say what it is", text, there: false });
    return text;
  }

  /** `bring` gets it to the machine. `made` is one that was made for another machine. */
  commit(
    machine: string,
    files: { path: string; text: string | null; now: string | null }[],
    subject: string,
    bring: (commit: string) => Promise<"there" | "away" | "waits">,
    commit = id(),
  ): string {
    const made = files.map(({ path, text, now }) => {
      const all = this.versions(machine, path, now);
      const version = { id: commit, time: Date.now(), author: "me", subject, text, there: false };
      all.unshift(version);
      return all;
    });
    const fails = files.some(({ path }) => path === "infra/proxy.network");
    const coming = bring(commit).then((way): Brought | undefined => {
      if (way !== "there") return way === "waits" ? { failure: null, waits: true } : undefined;
      for (const all of made) for (const version of all) version.there = true;
      const reason = "proxy.service: the service failed: exit-code";
      return { failure: fails ? { step: "start", commit, reason, since: Date.now(), again: false, edited: [] } : null, waits: false };
    });
    this.#coming.set(`${machine}/${commit}`, coming);
    return commit;
  }

  /** Undefined within, if the machine is offline. */
  outcome(machine: string, commit: string) {
    return this.#coming.get(`${machine}/${commit}`);
  }

  /** `text` gives what the machine has. */
  edits(machine: string, sync: MockSync, text: (path: string) => string | null): LocalEdit[] {
    const paths = sync.failures.flatMap(({ edited }) => edited);
    return paths.map((path) => {
      const after = text(`${sync.folder}/${path}`);
      const before = this.tip(machine, `${sync.folder}/${path}`, after);
      return { path, hash: after === null ? null : hashOf(after), isText: true, before, after, newer: false };
    });
  }
}
