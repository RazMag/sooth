// Answers `/api` in place of sooth, with the machines from data.ts. Only for
// `just mock`: nothing of this gets into a build.
//
// Any password logs in, except "wrong".

import { createHash } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";
import type { Plugin } from "vite";
import type {
  Action, ActionRequest, ActionsRequest, AddEnv, AddMachine, AddSync, AfterProblem, Alerts, Answers, BackUp,
  BackupEvent, BackupFolder, Backups, BackupStep, Brought, Check, CheckFile, CheckRequest, Committed, Conflict,
  Create, EnvFile, EnvFiles, ErrorCode, Event, FileText, FromV1, GitSync, HostKey, ImageUpdate, ImageUpdates, InGit, Link,
  LinkProblem, LogEvent, LogLine, LogOut, LookInGit, Machine, MachineDefault, Move, Named, Problem, RegistryLogin,
  Happened, Happening, RenewEvent, RenewRequest, RenewStep, SetAtBoot, SetAuthor, SetChecks, SetPassword, UnitLook,
  Remove, RemoveEnv, RemoveFile, RemoveFolder, RemoveSync, RenameFolder, Restore, Save, SaveFile, SetAlerts,
  GitTarget, LocalEdits, SetGitAccess, SetSync, SettleEdits, SetUpdateTimer, SetValue, SshAddress, Suggestion, Supplies, Switch, SwitchEvent,
  SwitchRequest, SwitchStep, SyncKey, Tested, TrustKey, Unit, UnitDetails, UnitState, Update, UpdateSuggestion, Usage,
  WantedUpdates,
} from "../src/api/types.ts";
import { about, alertFiles, commit, copyOf, facts, offline, type MockMachine, type MockSupplies, type MockSync, type MockUnit, syncUnit, timerOf, IMAGES, NO_IMAGE, NO_TAGS, portsOf, type Scenario, SCENARIOS, TAGS, unit as newUnit, volumesOf } from "./data.ts";
import { hashOf, Repos } from "./git.ts";
import { atBoot, booting, generated, history, SETTINGS } from "./looks.ts";
import { whyNotRenew } from "../src/renew.ts";
import { APPS } from "../src/status.ts";

const HOUR = 3_600_000;
const BEGAN = Date.now();
const ONLINE: Link = { state: "online" };
const RUNNING: UnitState = { active: "active", sub: "running", loaded: true };
/** The one in data.ts that never stays up. */
const FLAKY = "zigbee2mqtt.container";
/** Fails right after every start. */
const HOPELESS = "mosquitto.container";
/** Takes long to start, so that it can be stopped meanwhile. */
const SLOW = "sonarr.container";
/** On `vps`, someone else changes it a few seconds after it's edited. */
const MEDDLED = "caddy.container";

class Streams<T> {
  readonly #open = new Set<ServerResponse>();

  add(response: ServerResponse, first: T[]) {
    response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    response.write(":\n\n");
    this.#open.add(response);
    response.on("close", () => this.#open.delete(response));
    for (const event of first) response.write(`data: ${JSON.stringify(event)}\n\n`);
  }

  send(event: T) {
    for (const response of this.#open) response.write(`data: ${JSON.stringify(event)}\n\n`);
  }

  end() {
    for (const response of this.#open) response.end();
  }
}

/** A unit's log: some of the past, and what is added while the mock runs. */
class Journal {
  readonly streams = new Streams<LogEvent>();
  readonly lines: LogLine[] = [];
  #run = 0;
  /** What was last asked of the unit. */
  asked: object | undefined;

  constructor(readonly unit: MockUnit, isNew = false) {
    if (isNew || unit.log === "silent" || unit.log === "unreadable") return;
    const now = Date.now();
    for (const age of [26 * HOUR, 3 * HOUR, HOUR / 4]) {
      this.begin(now - age);
      for (let i = 1; i <= 40; i++) this.say(this.#words(i), now - age + i * 1_500);
      if (age > HOUR || unit.state?.active === "failed") this.end(now - age + 70_000, unit.state?.active === "failed");
    }
  }

  begin(time = Date.now()) {
    this.#run++;
    this.say(`Started ${this.unit.service} - ${this.unit.file}.`, time, "systemd");
  }

  end(time = Date.now(), failed = false) {
    if (failed) {
      this.say("\x1b[1;31mFATAL\x1b[0m can't open /data/config.yaml: permission denied", time);
      this.say(`${this.unit.service}: Main process exited, code=exited, status=1/FAILURE`, time, "systemd");
      this.say(`${this.unit.service}: Failed with result 'exit-code'.`, time, "systemd");
    } else {
      this.say(`Stopped ${this.unit.service} - ${this.unit.file}.`, time, "systemd");
    }
  }

  say(message: string, time = Date.now(), program = this.unit.file.replace(/\..*/, "")) {
    const line = { time, run: `run-${this.#run}`, program, message };
    this.lines.push(line);
    if (this.lines.length > 500) this.lines.shift();
    this.streams.send({ type: "lines", lines: [line] });
  }

  #words(i: number): string {
    switch (i % 8) {
      case 1:
        return `\x1b[32mINFO\x1b[0m listening on http://0.0.0.0:${8_000 + this.unit.file.length}`;
      case 3:
        return `\x1b[33mWARN\x1b[0m slow request: GET /items/${i * 37}?q=<b>not bold</b> took ${900 + i} ms`;
      case 5:
        return `\x1b[32mINFO\x1b[0m {"level":"info","user":"me","path":"/api/library/sections/all/refresh","agent":"Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36","status":200,"bytes":${i * 991}}`;
      case 6:
        return "Traceback:\n    at refresh (library.js:120)\n    at async main (index.js:12)";
      default:
        return `\x1b[32mINFO\x1b[0m GET /items/${i * 37} 200 ${3 + (i % 9)} ms`;
    }
  }

  #said = 40;
  talk() {
    this.say(this.#words(++this.#said));
  }
}

interface Live {
  tries: number;
  mock: MockMachine;
  happened: Happened[];
  rev: number;
  journals: Map<string, Journal>;
}

const live = (mock: MockMachine): Live => ({
  mock,
  happened: history(mock),
  tries: 0,
  rev: 1,
  journals: new Map(mock.units.map((unit) => [unit.file, new Journal(unit)])),
});

const KEY: HostKey = { kind: "ED25519", fingerprint: "SHA256:7gVq1T0xkJrE4mXy9bWc2ZsLh8NfPaDoUi5RtKeGvHw" };

/** What comes of trying an address is in its name: `off`, `locked` and `bare`
 *  fail, `login` works but its containers stop at logout. */
function lookOf(ssh: string): Tested {
  const failed = (problem: LinkProblem, message: string): Tested => ({ result: "failed", problem, message });
  const host = ssh.replace(/^.*@/, "");
  if (/off/.test(ssh)) return failed("unreachable", `can't reach the machine: ssh: connect to host ${host} port 22: No route to host`);
  if (/locked/.test(ssh)) return failed("loginRefused", `the machine refused the login: ${ssh}: Permission denied (publickey).`);
  if (/bare/.test(ssh)) return failed("missingProgram", "systemd-stdio-bridge is missing on this machine");
  return { result: "works", facts: facts(host, { linger: !/login/.test(ssh) }), quadlets: 0 };
}

class Mock {
  readonly events = new Streams<Event>();
  readonly #updaters = new Map<string, Updater>();
  #machines: Live[];
  readonly #timers: NodeJS.Timeout[] = [];
  loggedIn = true;

  constructor(scenario: Scenario) {
    // In the order of their names, as the server has them.
    this.#machines = SCENARIOS[scenario]().map(live).sort((a, b) => (a.mock.id < b.mock.id ? -1 : 1));
    this.#every(1_000, () => this.#talk("chatty"));
    this.#every(50, () => this.#talk("flood"));
    this.#every(12_000, () => this.#drop());
    this.#every(5_000, () => this.#crash());
  }

  stop() {
    for (const timer of this.#timers) clearInterval(timer);
    this.events.end();
    for (const { journals } of this.#machines) for (const j of journals.values()) j.streams.end();
  }

  snapshot(): Event {
    const machines = this.#machines.map(({ mock, rev }): Machine => {
      return {
        id: mock.id,
        ssh: mock.id === "local" ? null : (mock.ssh ?? `me@${mock.id}`),
        rev,
        link: mock.link,
        facts: mock.facts,
        units: mock.units.map((unit) => sent(mock, unit)),
        folder: folderOf(mock),
        supplies: suppliesOf(mock),
      };
    });
    return { type: "snapshot", machines };
  }

  settings = { ...SETTINGS };

  /** What happened, the newest first. */
  happened(id: string): Happened[] {
    const { happened, mock } = this.#machines.find((one) => one.mock.id === id)!;
    return happened.filter(({ name, what }) => what === "synced" || mock.units.some(({ file }) => file === name)).toSorted((a, b) => b.at - a.at);
  }

  #tell({ happened }: Live, { file, kind, syncs }: MockUnit, what: Happening, detail: string | null = null) {
    if (APPS.includes(kind) && syncs === null) happened.push({ at: Date.now(), what, name: file, times: 1, again: false, detail });
  }

  look(id: string, unit: MockUnit): UnitLook {
    const bad = unit.state?.active === "failed" || unit.state?.sub === "auto-restart";
    const own = this.find(id, unit.file)!.journal.lines.filter(({ program }) => program !== "systemd");
    return {
      atBoot: atBoot(unit, this.machine(id)!.units),
      since: bad ? (this.find(id, unit.file)!.journal.lines.at(-1)?.time ?? null) : null,
      result: bad ? "exit-code" : null,
      said: (bad && own.at(-1)?.message) || null,
    };
  }

  /** What podman would have waiting is new, and the rest isn't. */
  async renew(id: string, file: string, send: (event: RenewEvent) => void) {
    const say = (step: RenewStep, code?: ErrorCode, message = "") =>
      send({ machine: id, file, step, problem: code ? { code, message, details: null } : null });
    const machine = this.machine(id)!;
    const { unit } = this.find(id, file)!;
    say("downloading");
    await new Promise((done) => setTimeout(done, 1_800));
    const why = whyNotRenew(sent(machine, unit));
    if (why) return say("downloading", "badRequest", why);
    if (unit.image?.startsWith(NO_TAGS)) {
      return say("downloading", "machine", `podman pull failed: Error: initializing source docker://${unit.image}: reading manifest: unauthorized: authentication required`);
    }
    const waits = machine.updates?.waiting?.includes(file) || file === HOPELESS;
    if (!waits) return say("nothingNew");
    machine.updates = { ...machine.updates, waiting: machine.updates?.waiting?.filter((other) => other !== file) };
    if (unit.state?.active !== "active" && unit.state?.active !== "failed") return say("ready");
    say("restarting");
    const problem = await this.act(id, file, "restart");
    if (problem) say("restarting", "unitFailed", problem);
    else say("updated");
  }

  readonly repos = new Repos();

  /** What the machine has at that path in its quadlet folder. */
  textAt(id: string, path: string): string | null {
    const machine = this.machine(id)!;
    const unit = machine.units.find(({ folder, file }) => (folder ? `${folder}/${file}` : file) === path);
    return unit?.text ?? machine.files?.[path] ?? null;
  }

  /** The other folders that come from the same place, with the machine each is on. */
  shared(id: string, { remote, branch, path }: MockSync): { id: string; sync: MockSync }[] {
    const all = this.#machines.flatMap(({ mock }) => (mock.syncs ?? []).map((sync) => ({ id: mock.id, sync })));
    return all.filter((one) => one.id !== id && one.sync.remote === remote && one.sync.branch === branch && one.sync.path === path);
  }

  /** Commits, and has the sync of that folder bring it, on all machines. `apply` is what it does on each. */
  commit(id: string, sync: MockSync, files: { path: string; text: string | null }[], message: string, apply: (id: string) => Promise<void>): Committed {
    const targets = [{ id, sync }, ...this.shared(id, sync)];
    let commit: string | undefined;
    for (const { id: at, sync } of targets) {
      const all = files.map((file) => ({ ...file, now: this.textAt(at, file.path) }));
      const bring = async (made: string) => {
        if (this.machine(at)!.link.state !== "online") return "away";
        if (at !== id && sync.at === undefined) return "waits";
        sync.failures = [];
        await this.sync(at, sync, async () => {
          sync.commit = { id: made, subject: message, time: Date.now(), since: Date.now() };
          await apply(at);
        });
        return "there";
      };
      commit = this.repos.commit(at, all, message, bring, commit);
    }
    return { commit: commit!, targets: targets.map(targetOf) };
  }

  find(machine: string, file: string) {
    const found = this.#machines.find(({ mock }) => mock.id === machine);
    const journal = found?.journals.get(file);
    return found && journal && { link: found.mock.link, unit: journal.unit, journal };
  }

  /** False if there is no such machine. Takes as long as a real one might. */
  async retry(id: string): Promise<boolean> {
    const machine = this.#machines.find(({ mock }) => mock.id === id);
    if (!machine) return false;
    await new Promise((done) => setTimeout(done, 1_000));
    const { mock } = machine;
    const trusted = this.#trusted.has(`me@${id}`);
    if ((++machine.tries >= 2 || trusted) && mock.solved && mock.link.state !== "online") {
      mock.link = ONLINE;
      mock.facts = mock.solved;
      this.#update(machine, { link: mock.link, facts: mock.facts, supplies: suppliesOf(mock) ?? undefined });
    }
    return true;
  }

  readonly #trusted = new Set<string>();
  trust(ssh: string) {
    this.#trusted.add(ssh);
  }

  async test(ssh: string): Promise<Tested> {
    await new Promise((done) => setTimeout(done, 1_000));
    const found = lookOf(ssh);
    if (this.#trusted.has(ssh) || (found.result === "failed" && found.problem === "unreachable")) return found;
    return { result: "failed", problem: "unknownKey", message: "this machine's key isn't known yet" };
  }

  /** Or else what is wrong with it. */
  async add({ name, ssh }: AddMachine): Promise<string | null> {
    if (this.machine(name)) return `there is a machine called ${name} already`;
    const tested = await this.test(ssh);
    const works = tested.result === "works";
    const link = works ? ONLINE : offline(tested.problem, tested.message, 0);
    this.#machines.push(live({ id: name, ssh, link, facts: works ? tested.facts : null, units: [] }));
    this.#machines.sort((a, b) => (a.mock.id < b.mock.id ? -1 : 1));
    this.events.send(this.snapshot());
    return null;
  }

  async forget(id: string) {
    await new Promise((done) => setTimeout(done, 300));
    this.#machines = this.#machines.filter(({ mock }) => mock.id !== id);
    this.events.send(this.snapshot());
  }

  /** Null if it worked. One with `strict` in its name lets nobody do it. */
  async linger(id: string): Promise<string | null> {
    await new Promise((done) => setTimeout(done, 500));
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    if (/strict/.test(id)) return "loginctl enable-linger failed: Could not enable linger: Access denied";
    machine.mock.facts = { ...machine.mock.facts!, linger: true };
    this.#update(machine, { facts: machine.mock.facts });
    return null;
  }

  /** Writes the file, and says what is in it if it isn't the one that was edited. */
  async save(machineId: string, file: string, { text, hash }: Save): Promise<FileText | null> {
    await new Promise((done) => setTimeout(done, 600));
    const { unit } = this.find(machineId, file)!;
    if (detailsOf(unit).hash !== hash) return detailsOf(unit);
    this.#write(machineId, unit, text);
    return null;
  }

  async switch({ machine, file, tag, hash, backup }: Switch, send: (event: SwitchEvent) => void) {
    const say = (step: SwitchStep, code?: ErrorCode, message = "") =>
      send({ machine, file, step, problem: code ? { code, message, details: null } : null });
    say("downloading");
    await new Promise((done) => setTimeout(done, 3_000));
    const { unit } = this.find(machine, file)!;
    const text = unit.text.replace(/^(Image=.*:).*$/m, `$1${tag}`);
    if (unit.image!.replace(/:[^:/]*$/, `:${tag}`) === NO_IMAGE) {
      return say("downloading", "machine", `podman pull failed: Error: initializing source docker://${NO_IMAGE}: reading manifest ${tag}: denied`);
    }
    if (backup.length > 0) {
      say("backingUp");
      const { problem } = await this.backUp(machine, backup, () => undefined);
      if (problem) return say("backingUp", problem.code, problem.message);
    }
    say("saving");
    const sync = this.machine(machine)!.syncs?.find(({ folder }) => unit.folder === folder);
    if (sync) {
      const path = `${unit.folder}/${unit.file}`;
      const made = this.commit(machine, sync, [{ path, text }], `Switch ${file.split(".")[0]} to ${tag}`, async (id) => {
        const there = this.find(id, file)?.unit;
        if (!there || there.text === text) return;
        this.edit(id, there, text);
        if (there.state?.sub === "running") await this.act(id, file, "restart");
      });
      say("restarting");
      await this.repos.outcome(machine, made.commit);
      return say("done");
    }
    if (await this.save(machine, file, { text, hash })) return say("saving", "conflict", "the file has changed in the meantime");
    say("restarting");
    const problem = unit.state && unit.state.active !== "inactive" ? await this.act(machine, file, "restart") : null;
    if (problem) say("restarting", "unitFailed", problem);
    else say("done");
  }

  /** `mosquitto-data` doesn't fit, and restoring `old-wiki` fails half way. Answers with the last event. */
  async backUp(id: string, volumes: string[], send: (event: BackupEvent) => void, from?: string): Promise<BackupEvent> {
    const mock = this.machine(id)!;
    const event = { volume: null, files: [], problem: null, after: null };
    const say = async (step: BackupStep, ms: number, volume: string | null = null) => {
      send({ ...event, step, volume });
      await new Promise((done) => setTimeout(done, ms));
    };
    const failed = (after: AfterProblem, message: string): BackupEvent =>
      ({ ...event, step: "done", after, problem: { code: "machine", message, details: null } });
    await say("checking", 700);
    if (mock.backups?.problem) return failed("asBefore", mock.backups.problem);
    if (volumes.includes("mosquitto-data")) {
      return failed("asBefore", "there isn't enough room in /home/me/sooth-backups: 81GB are needed, and 52GB are free");
    }
    const users = mock.units.filter((unit) => APPS.includes(unit.kind) && unit.state?.sub === "running" && volumesOf(mock.units, unit).some((name) => volumes.includes(name)));
    if (users.length > 0) {
      send({ ...event, step: "stopping" });
      await Promise.all(users.map(({ file }) => this.act(id, file, "stop")));
    }
    const files: string[] = [];
    for (const volume of from?.startsWith("no ") ? [] : volumes) {
      await say("copying", 2_500, volume);
      const copy = copyOf(volume, Date.now(), 217e6);
      mock.backups = { ...mock.backups, files: [copy, ...(mock.backups?.files ?? [])] };
      files.push(copy.file);
    }
    if (from !== undefined) {
      await say("restoring", 2_000, volumes[0]);
      if (volumes[0] === "old-wiki") return failed("notWhole", "unexpected EOF");
    }
    if (users.length > 0) {
      send({ ...event, step: "starting" });
      await Promise.all(users.map(({ file }) => this.act(id, file, "start")));
    }
    return { ...event, step: "done", files };
  }

  readonly #started = new Map<MockUnit, number>();
  /** Made up, but each unit has its own, and it moves a little. */
  usage(id: string, files: string[]): Usage {
    const at = Date.now();
    const units = files.flatMap((file) => {
      const unit = this.find(id, file)?.unit;
      if (unit?.state?.active !== "active") return [];
      const seed = [...file].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 9_973, 7);
      const since = this.#started.get(unit) ?? BEGAN - (seed % 400) * 1_800_000;
      const busy = (seed % 17) ** 2 / 200;
      return {
        file,
        cpu: Math.round((at - since) * 1_000 * busy + Math.random() * 20_000),
        memory: 4e6 + seed * 120_000 + Math.round(Math.random() * 2e6),
        since,
      };
    });
    return { at, units };
  }

  /** Changes what a machine has for its quadlets. */
  async supply(id: string, change: (supplies: MockSupplies) => void) {
    await new Promise((done) => setTimeout(done, 500));
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    change((machine.mock.supplies ??= {}));
    this.#update(machine, { supplies: suppliesOf(machine.mock) ?? undefined });
  }

  syncs(id: string): GitSync[] {
    return (this.machine(id)?.syncs ?? []).map((sync) => {
      const { at: _, ...rest } = sync;
      return { ...rest, timer: timerOf(sync), asked: sync.commit || sync.failures.length > 0 ? this.#synced.get(sync) ?? Date.now() - 2 * 60_000 : null };
    });
  }
  readonly #synced = new Map<MockSync, number>();

  /** A new one, or one that goes by something else from now on. */
  setSync(id: string, sync: MockSync) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const all = (machine.mock.syncs ??= []);
    const at = all.findIndex(({ file }) => file === sync.file);
    const made = syncUnit(sync);
    if (at < 0) {
      all.push(sync);
      machine.mock.units.push(made);
      machine.journals.set(made.file, new Journal(made, true));
      this.#update(machine, { units: [sent(machine.mock, made)], folder: folderOf(machine.mock) });
    } else {
      all[at] = sync;
      this.#write(id, machine.journals.get(sync.file)!.unit, made.text);
    }
  }

  /** Addresses with `gone` or `wrong` in them can't be reached. */
  async sync(id: string, sync: MockSync, more = async () => {}) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const journal = machine.journals.get(sync.file)!;
    const become = async (active: UnitState["active"], sub: string, ms = 0) => {
      journal.unit.state = { active, sub, loaded: true };
      this.#update(machine, { units: [sent(machine.mock, journal.unit)] });
      await new Promise((done) => setTimeout(done, ms));
    };
    journal.begin();
    await become("activating", "start", 3_000);
    this.#synced.set(sync, Date.now());
    const [host] = /(?:gone|wrong)[\w.-]*/.exec(sync.remote) ?? [];
    const refused = sync.failures.find(({ step, edited }) => step === "check" || edited.length > 0);
    if (host) {
      const since = sync.failures.find(({ step }) => step === "fetch")?.since ?? Date.now();
      sync.failures = [{ step: "fetch", commit: null, again: true, since, edited: [], reason: `ssh: connect to host ${host} port 22: No route to host\nfatal: Could not read from remote repository.` }];
    } else if (!refused) {
      sync.failures = [];
      if (!sync.commit) {
        sync.commit = commit("a81b30f", "Add the first two", 20);
        sync.commit!.since = Date.now();
        for (const name of ["hello", "world"]) {
          const file = `${sync.folder.split("/").at(-1)}-${name}.container`;
          if (machine.journals.has(file)) continue;
          const unit = newUnit(`${sync.folder}/${file}`, `docker.io/example/${name}:1`, { log: "chatty" });
          machine.mock.units.push(unit);
          machine.journals.set(file, new Journal(unit, true));
        }
      }
    }
    await more();
    for (const { reason } of sync.failures) journal.say(reason);
    journal.say(sync.failures.length > 0 ? "sync failed" : `up to date with ${sync.commit!.id.slice(0, 7)}`);
    journal.end();
    await become("inactive", "dead");
    this.#update(machine, { units: machine.mock.units.map((unit) => sent(machine.mock, unit)), folder: folderOf(machine.mock) });
  }

  async removeSync(id: string, sync: MockSync, containers: boolean) {
    const { mock } = this.#machines.find(({ mock }) => mock.id === id)!;
    mock.syncs = mock.syncs!.filter((other) => other !== sync);
    const gone = mock.units.filter(({ file, folder }) => file === sync.file || (containers && `${folder}/`.startsWith(`${sync.folder}/`)));
    for (const unit of gone) await this.remove(id, unit, true);
    mock.emptyFolders = mock.emptyFolders?.filter((folder) => !`${folder}/`.startsWith(`${sync.folder}/`));
    this.#update(this.#machines.find((one) => one.mock === mock)!, { folder: folderOf(mock) });
  }

  updater(machine: MockMachine): Updater {
    const there = this.#updaters.get(machine.id) ?? new Updater(this, machine);
    this.#updaters.set(machine.id, there);
    return there;
  }

  machine(id: string): MockMachine | undefined {
    return this.#machines.find(({ mock }) => mock.id === id)?.mock;
  }

  async create(id: string, { file, folder, text }: Create) {
    await new Promise((done) => setTimeout(done, 600));
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const unit = newUnit(folder ? `${folder}/${file}` : file, null, {
      state: { active: "inactive", sub: "dead", loaded: true },
      log: "chatty",
    });
    machine.mock.units.push(unit);
    machine.journals.set(file, new Journal(unit, true));
    this.#write(id, unit, text);
    this.#update(machine, { folder: folderOf(machine.mock) });
  }

  move(id: string, unit: MockUnit, folder: string) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const files = (machine.mock.files ??= {});
    for (const path of ownOf(machine.mock, unit)) {
      const to = path.slice(unit.folder ? unit.folder.length + 1 : 0);
      files[folder ? `${folder}/${to}` : to] = files[path]!;
      delete files[path];
    }
    // An emptied folder stays.
    if (unit.folder) (machine.mock.emptyFolders ??= []).push(unit.folder);
    unit.folder = folder;
    this.#update(machine, { units: [sent(machine.mock, unit)], folder: folderOf(machine.mock) });
  }

  /** Null removes it. */
  write(id: string, path: string, text: string | null) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const files = (machine.mock.files ??= {});
    if (text === null) delete files[path];
    else files[path] = text;
    if (!path.endsWith(".conf")) return;
    this.#update(machine, { units: machine.mock.units.map((u) => sent(machine.mock, u)), folder: folderOf(machine.mock) });
  }

  rename(id: string, folder: string, to: string) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    const { mock } = machine;
    const renamed = (path: string) => (`${path}/`.startsWith(`${folder}/`) ? to + path.slice(folder.length) : path);
    for (const unit of mock.units) unit.folder = renamed(unit.folder);
    mock.emptyFolders = mock.emptyFolders?.map(renamed);
    mock.files = Object.fromEntries(Object.entries(mock.files ?? {}).map(([path, text]) => [renamed(path), text]));
    this.#update(machine, { units: mock.units.map((unit) => sent(mock, unit)), folder: folderOf(mock) });
  }

  removeFolder(id: string, folder: string) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    machine.mock.emptyFolders = machine.mock.emptyFolders?.filter((other) => other !== folder);
    this.#update(machine, { folder: folderOf(machine.mock) });
  }

  async remove(id: string, unit: MockUnit, own: boolean) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    if (own) for (const path of ownOf(machine.mock, unit)) delete machine.mock.files?.[path];
    if (unit.state?.active === "active") await this.act(id, unit.file, "stop");
    machine.mock.units = machine.mock.units.filter((other) => other !== unit);
    machine.journals.delete(unit.file);
    if (unit.folder) (machine.mock.emptyFolders ??= []).push(unit.folder);
    const units = machine.mock.units.map((unit) => sent(machine.mock, unit));
    this.#update(machine, { units, removed: [unit.file], folder: folderOf(machine.mock) });
  }

  #meddled = false;
  meddle(machineId: string, unit: MockUnit) {
    if (this.#meddled || machineId !== "vps" || unit.file !== MEDDLED) return;
    this.#meddled = true;
    const more = "# Added by someone else.\nPublishPort=8443:443\n";
    setTimeout(() => this.#write(machineId, unit, unit.text.replace("\n\n[Install]", `\n${more}\n[Install]`)), 6_000);
  }

  edit(machineId: string, unit: MockUnit, text: string) {
    this.#write(machineId, unit, text);
  }

  #write(machineId: string, unit: MockUnit, text: string) {
    const { errors, problems } = check(unit, text);
    unit.text = text;
    unit.problems = problems;
    Object.assign(unit, about(text));
    unit.image = /^Image=(.*)$/m.exec(text)?.[1] ?? null;
    if (unit.state) unit.state = { ...unit.state, loaded: errors.length + problems.length === 0 };
    const machine = this.#machines.find(({ mock }) => mock.id === machineId)!;
    // Other quadlets can have other ports now.
    this.#update(machine, { units: machine.mock.units.map((unit) => sent(machine.mock, unit)) });
  }

  /** Null if it worked, or else what was wrong. */
  async act(machineId: string, file: string, action: Action): Promise<string | null> {
    const machine = this.#machines.find(({ mock }) => mock.id === machineId)!;
    const journal = machine.journals.get(file)!;
    const { unit } = journal;
    const mine = (journal.asked = {});
    const become = async (active: UnitState["active"], sub: string, ms = 0) => {
      // Another one has taken its place.
      if (journal.asked !== mine) return false;
      unit.state = { active, sub, loaded: true };
      this.#update(machine, { units: [sent(machine.mock, unit)] });
      await new Promise((done) => setTimeout(done, ms));
      return journal.asked === mine;
    };
    const up = unit.state?.active === "active" || unit.state?.active === "activating";
    if (action !== "start" && up) {
      if (!(await become("deactivating", "stop-sigterm", 1_500))) return null;
      journal.end();
    }
    if (action === "stop") {
      await become("inactive", "dead");
      this.#tell(machine, unit, "stopped");
      return null;
    }
    if (!(await become("activating", "start", file === SLOW ? 20_000 : 1_500))) return null;
    journal.begin();
    this.#started.set(unit, Date.now());
    const worked = !(await become("active", "running", 1_000)) || file !== HOPELESS;
    this.#tell(machine, unit, worked ? (up ? "restarted" : "started") : "failed", worked ? null : "exit-code");
    if (worked) return null;
    journal.end(undefined, true);
    await become("failed", "failed");
    return "the service failed: exit-code";
  }

  #every(ms: number, act: () => void) {
    this.#timers.push(setInterval(act, ms));
  }

  #update(machine: Live, what: Partial<Update>) {
    const since = machine.rev++;
    const update = { machine: machine.mock.id, since, rev: machine.rev, units: [], removed: [], ...what };
    this.events.send({ type: "update", ...update });
  }

  #talk(log: MockUnit["log"]) {
    for (const { mock, journals } of this.#machines) {
      if (mock.link.state !== "online") continue;
      for (const j of journals.values()) {
        if (j.unit.log === log && j.unit.state?.sub === "running") j.talk();
      }
    }
  }

  #drop() {
    for (const machine of this.#machines.filter(({ mock }) => mock.drops)) {
      const { mock, journals } = machine;
      const problem = "unreachable" as const;
      const message = `can't reach the machine: ssh: connect to host ${mock.id} port 22: Connection timed out`;
      const gone: Link = { state: "offline", since: Date.now(), problem, message };
      mock.link = mock.link.state === "online" ? gone : ONLINE;
      this.#update(machine, { link: mock.link });
      if (mock.link.state !== "online") {
        for (const j of journals.values()) j.streams.send({ type: "failed", message });
      }
    }
  }

  /** Up for five seconds, then waiting five seconds for the next try. */
  #crash() {
    for (const machine of this.#machines) {
      const journal = machine.journals.get(FLAKY);
      if (!journal || machine.mock.link.state !== "online") continue;
      const { unit } = journal;
      const up = unit.state?.sub === "running";
      if (!up && unit.state?.sub !== "auto-restart") continue;
      unit.state = up ? { active: "activating", sub: "auto-restart", loaded: true } : RUNNING;
      if (up) journal.end(undefined, true);
      else journal.begin();
      this.#update(machine, { units: [sent(machine.mock, unit)] });
    }
  }
}

function suppliesOf(mock: MockMachine): Supplies | null {
  const { facts, supplies = {} } = mock;
  const volumes = supplies.problem ? [] : madeVolumes(mock).map((name) => ({ name, driver: "local" }));
  const { secrets = [], problem = null, logins = [], variables = [] } = supplies;
  return facts && { secrets: secrets.map(({ name, changed }) => ({ name, changed })), volumes, problem, logins, variables };
}

const detailsOf = ({ text, problems }: MockUnit): FileText => ({ text, problems, hash: hashOf(text) });

function folderOf(mock: MockMachine): Machine["folder"] {
  const folders = mock.units.map((unit) => unit.folder).filter((folder) => folder !== "");
  const files = Object.keys(mock.files ?? {});
  const all = [...new Set([...folders, ...(mock.emptyFolders ?? [])])].sort();
  const full = [...folders, ...files].map((path) => `${path}/`);
  return {
    folders: all,
    empty: all.filter((folder) => !full.some((path) => path.startsWith(`${folder}/`))),
    dropIns: files.filter((path) => path.endsWith(".conf")),
    notText: [],
    ignored: [],
  };
}

/** Roughly podman's rules: see `crates/quadlet/src/dropins.rs`. */
function dropInsOf(mock: MockMachine, { file, kind }: MockUnit): string[] {
  const applies = (path: string) => {
    const folder = path.split("/").at(-2) ?? "";
    const beginning = folder.endsWith(`-.${kind}.d`) && folder.slice(0, -`.${kind}.d`.length);
    return folder === `${file}.d` || folder === `${kind}.d` || (beginning && file.startsWith(beginning));
  };
  const name = (path: string) => path.split("/").at(-1)!;
  const all = Object.keys(mock.files ?? {}).filter((path) => path.endsWith(".conf") && applies(path));
  // Of several with one name, only the one that is most about this quadlet.
  const folder = (path: string) => path.split("/").at(-2)!;
  const best = new Map(all.sort((a, b) => folder(a).length - folder(b).length).map((path) => [name(path), path]));
  return [...best.values()].sort((a, b) => (name(a) < name(b) ? -1 : 1));
}

/** As in `crates/quadlet/src/dropins.rs`. */
function defaultsOf({ files = {} }: MockMachine): MachineDefault[] {
  return Object.entries(files).flatMap(([path, text]) => {
    const [, beginning = "", kind] = /(?:^|\/)(?:([^/]*-)\.)?([a-z]+)\.d\/[^/]+\.conf$/.exec(path) ?? [];
    return kind ? { path, ...textOf(path, text), kind: kind as Unit["kind"], beginning } : [];
  });
}

const besides = (folder: string, name: string) => (folder ? `${folder}/${name}` : name);

/** What `EnvironmentFile=` says, and the path if it's in the folder. */
function envOf(unit: MockUnit): { written: string; path: string | null }[] {
  const all = [...unit.text.matchAll(/^EnvironmentFile=(.*)$/gm)].flatMap((found) => found[1]!.split(/\s+/));
  return all.map((written) => ({
    written,
    path: /^[/%]/.test(written) ? null : besides(unit.folder, written.replace(/^\.\//, "")),
  }));
}

const envUsers = (mock: MockMachine, unit: MockUnit, path: string) =>
  mock.units.filter((u) => u !== unit && envOf(u).some((env) => env.path === path)).map((u) => u.file);

function ownOf(mock: MockMachine, unit: MockUnit): string[] {
  const dropIns = dropInsOf(mock, unit).filter((path) => path.startsWith(besides(unit.folder, `${unit.file}.d/`)));
  const envs = envOf(unit).flatMap(({ path }) => path ?? []);
  return [...dropIns, ...envs.filter((path) => mock.files?.[path] !== undefined && envUsers(mock, unit, path).length === 0)];
}

function textOf(path: string, text: string): FileText {
  if (path.endsWith(".conf")) return { text, hash: hashOf(text), problems: check({ file: path, service: "" }, text).problems };
  const lines = text.split("\n").map((line, i) => ({ line: i + 1, bad: line.trimStart().startsWith("=") }));
  const problems = lines.filter(({ bad }) => bad).map(({ line }) => ({ line, message: "a variable needs a name before the =" }));
  return { text, hash: hashOf(text), problems };
}

/** Whether the text of one names the file of the other. */
const uses = (one: MockUnit, other: MockUnit) =>
  one !== other && one.text.split(/[\n=,:]/).includes(other.file);

const KEYS =
  "Image AddDevice LogDriver ContainerName Pod PublishPort ExposeHostPort Volume Network Environment EnvironmentFile Secret Label AutoUpdate Exec HealthCmd Notify User UserNS Pull Yaml Driver ServiceName ImageTag SetWorkingDirectory".split(" ");

/** Roughly what podman would say. */
function check({ file, service }: Pick<MockUnit, "file" | "service">, text: string): Check {
  const problems: Problem[] = [];
  const errors: Check["errors"] = [];
  const warnings: Check["warnings"] = [];
  let section = "";
  let continues = false;
  text.split("\n").forEach((line, i) => {
    const bare = line.trim();
    if (bare === "" || bare.startsWith("#") || bare.startsWith(";")) return;
    const isValue = continues;
    continues = bare.endsWith("\\");
    if (isValue) return;
    if (bare.startsWith("[")) {
      section = bare.slice(1, -1);
      if (!bare.endsWith("]")) problems.push({ line: i + 1, message: "this is not a valid section name" });
      return;
    }
    const [, key, value] = /^([\w-]+)\s*=\s*(.*)$/.exec(bare) ?? [];
    if (!key) problems.push({ line: i + 1, message: "expected Key=Value, [Section] or a comment" });
    else if (!["Unit", "Service", "Install"].includes(section) && !KEYS.includes(key)) {
      const message = `converting "${file}": unsupported key '${key}' in group '${section}' in ${file}`;
      errors.push({ line: i + 1, message });
    } else if (key === "Image" && !value!.includes("/")) {
      const message = `Warning: ${file} specifies the image "${value}" which not a fully qualified image name.`;
      warnings.push({ line: null, message });
    }
  });
  if (problems.length > 0) return { problems, errors: [], warnings: [], lost: [], changed: [] };
  return { problems, errors, warnings, lost: errors.length > 0 ? [service] : [], changed: [] };
}

/** Without what the event stream doesn't have. */
function sent(mock: MockMachine, unit: MockUnit): Unit {
  const { text: _, problems: __, log: ___, ...rest } = unit;
  return { ...rest, ...portsOf(mock.units, unit), ...imageOf(mock, unit), volumes: volumesOf(mock.units, unit), dropIns: dropInsOf(mock, unit) };
}

/** Podman makes them when what uses them starts for the first time. */
function madeVolumes({ units, supplies }: MockMachine): string[] {
  const used = units.filter(({ state }) => state?.loaded && state.active !== "inactive").flatMap((unit) => volumesOf(units, unit));
  return [...new Set([...(supplies?.volumes ?? []), ...used])].sort();
}

function imageOf({ units }: MockMachine, { kind, image, file }: MockUnit): Pick<Unit, "runs" | "imageFrom"> {
  if (kind !== "container" || !image) return { runs: null, imageFrom: null };
  if (!image.endsWith(".image")) return { runs: image, imageFrom: file };
  const other = units.find((unit) => unit.file === image);
  return { runs: other?.image ?? null, imageFrom: other?.file ?? null };
}

/** What podman does by itself on one machine. */
class Updater {
  checking = false;
  checked: number | null = null;
  running = false;

  constructor(readonly mock: Mock, readonly machine: MockMachine) {}

  check() {
    if (this.checking) return;
    this.checking = true;
    setTimeout(() => ([this.checking, this.checked] = [false, Date.now()]), 2_500);
  }

  async run() {
    const { updates = {}, units, id } = this.machine;
    this.running = true;
    const mine = units.filter(({ autoUpdate, state }) => autoUpdate && state?.active === "active");
    const done: Record<string, ImageUpdate["done"]> = {};
    for (const { file } of mine) {
      const isNew = updates.waiting?.includes(file);
      if (isNew) await this.mock.act(id, file, "restart");
      done[file] = !isNew ? "nothing" : file.includes("redis") ? "rolledBack" : "updated";
    }
    this.machine.updates = { ...updates, last: { at: Date.now(), done }, waiting: updates.waiting?.filter((file) => done[file] === "rolledBack") };
    this.running = false;
  }

  answer(): ImageUpdates {
    const { updates = {}, units } = this.machine;
    if (this.checked === null) this.check();
    const containers = units.filter(({ kind }) => kind === "container");
    const about = (file: string, done: ImageUpdate["done"]): ImageUpdate[] => {
      const unit = units.find((unit) => unit.file === file);
      return unit ? [{ service: unit.service, file, image: unit.image!, done }] : [];
    };
    const midnight = new Date();
    midnight.setHours(24, 0, 0, 0);
    return {
      timer: updates.missing
        ? null
        : {
            name: "podman-auto-update.timer", description: "Podman auto-update timer", starts: "podman-auto-update.service",
            waitsFor: [{ what: "calendar", at: "*-*-* 00:00:00" }], active: updates.on ? "active" : "inactive",
            startsAtBoot: updates.startsAtBoot ?? !!updates.on, next: updates.on ? midnight.getTime() : null, last: null, run: null,
          },
      running: this.running,
      last: updates.last
        ? { at: updates.last.at, updates: Object.entries(updates.last.done).flatMap(([file, done]) => about(file, done)), problem: updates.last.problem ?? null }
        : null,
      logProblem: null,
      checking: this.checking,
      checked: this.checked,
      waiting: this.checked === null ? [] : (updates.waiting ?? []).flatMap((file) => about(file, "waiting")),
      problem: updates.problem ?? null,
      tags: this.checked === null
        ? []
        : containers.flatMap(({ file, image }) => {
            if (!/:\D?\d/.test(image ?? "")) return [];
            const problem = image!.startsWith(NO_TAGS)
              ? "podman search --list-tags failed: 1 error occurred:\n\t* getting repository tags: fetching tags list: unauthorized: authentication required"
              : null;
            // A single number is a series, if nothing else is said.
            const { moves = /:v?\d+(-\w+)?$/.test(image!), follow = [], upgrades = [] } = TAGS[image!] ?? {};
            return [{ file, image: image!.replace(/:[^:/]*$/, ""), moves: !problem && moves, follow, upgrades, problem }];
          }),
      images: containers.map(({ file, image, text, state }) => {
        const { version = null, page = null, health = null } = IMAGES[image ?? ""] ?? {};
        const up = state?.active === "active";
        const exact = image && TAGS[image]?.follow ? image.split(":")[1]! : null;
        const waits = up && text.includes("Notify=healthy");
        return { file, page, version: up ? (version ?? exact) : null, health: waits ? "waits" : up ? health : null };
      }),
    };
  }
}

function json(response: ServerResponse, status: number, body: unknown) {
  response.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
  response.end(JSON.stringify(body));
}

function refuse(response: ServerResponse, status: number, code: ErrorCode, message: string) {
  json(response, status, { code, message, details: null });
}

const bodies = new WeakMap<IncomingMessage, Promise<string>>();

/** Can be asked twice. */
function read(request: IncomingMessage): Promise<string> {
  const all = async () => {
    let text = "";
    for await (const chunk of request) text += chunk;
    return text;
  };
  const body = bodies.get(request) ?? all();
  bodies.set(request, body);
  return body;
}

const targetOf = ({ id, sync }: { id: string; sync: MockSync }): GitTarget => ({ machine: id, sync: sync.file, folder: sync.folder });

/** Everything about folders from git, but the syncs. False if it's about something else. */
async function answerGit(mock: Mock, request: IncomingMessage, response: ServerResponse, route: string): Promise<boolean> {
  const [, method, encoded, rest] = /^(\w+) \/api\/machines\/([^/]+)\/(.*)$/.exec(route) ?? [];
  const id = decodeURIComponent(encoded ?? "");
  const machine = mock.machine(id);
  if (!machine || rest === undefined) return false;
  const { repos } = mock;
  const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
  const syncFor = (path: string) => machine.syncs?.find(({ folder }) => path.startsWith(`${folder}/`));
  const body = method === "GET" ? {} : (JSON.parse((await read(request)) || "{}") as Record<string, unknown>);

  const commit = /^syncs\/[^/]+\/commits\/([0-9a-f]{40})$/.exec(rest)?.[1];
  if (commit) {
    const outcome = repos.outcome(id, commit);
    const brought = await outcome;
    if (!outcome) refuse(response, 404, "notFound", `sooth isn't bringing ${commit} to ${id}`);
    else if (brought) json(response, 200, brought satisfies Brought);
    else refuse(response, 503, "offline", `${id} is offline`);
    return true;
  }
  if (rest === "commits/look") {
    const { path } = body as unknown as LookInGit;
    const sync = syncFor(path)!;
    await wait(700);
    const problem = repos.problem(sync);
    const text = problem?.reached === false ? null : repos.tip(id, path, mock.textAt(id, path));
    const file = text === null ? null : textOf(path, text);
    json(response, 200, { reached: problem?.reached ?? true, file, problem: problem?.message ?? null, shared: problem?.reached === false ? [] : mock.shared(id, sync).map(targetOf) } satisfies InGit);
    return true;
  }
  const pastOf = /^units\/([^/]+)\/history$/.exec(rest)?.[1];
  if (pastOf) {
    const { unit } = mock.find(id, decodeURIComponent(pastOf))!;
    const path = `${unit.folder}/${unit.file}`;
    await wait(500);
    const problem = repos.problem(syncFor(path)!);
    if (problem?.reached === false) refuse(response, 502, "git", problem.message);
    else json(response, 200, repos.history(id, path, unit.text));
    return true;
  }
  const [, file, what] = /^syncs\/([^/]+)\/(edits|access)$/.exec(rest) ?? [];
  if (what) {
    const sync = machine.syncs!.find((sync) => sync.file === decodeURIComponent(file!))!;
    await wait(600);
    if (what === "access") {
      if (method === "GET") json(response, 200, repos.access(sync));
      else {
        repos.setAccess(sync, body as unknown as SetGitAccess);
        response.writeHead(204).end();
      }
      return true;
    }
    const edits = repos.edits(id, sync, (path) => mock.textAt(id, path));
    if (method === "GET") {
      json(response, 200, { files: edits, shared: mock.shared(id, sync).map(targetOf) } satisfies LocalEdits);
      return true;
    }
    const { message } = body as unknown as SettleEdits;
    if (message) {
      const files = edits.map(({ path, after }) => ({ path: `${sync.folder}/${path}`, text: after }));
      json(response, 200, mock.commit(id, sync, files, message, async () => {}));
      return true;
    }
    sync.failures = [];
    await mock.sync(id, sync, async () => {
      for (const { path, before } of edits) {
        const { unit } = mock.find(id, path.split("/").at(-1)!)!;
        mock.edit(id, unit, before!);
      }
    });
    response.writeHead(204).end();
    return true;
  }

  if (typeof body.message !== "string") return false;
  const { message } = body;
  const [, encodedFile, move] = /^units\/([^/]+?)(\/move)?$/.exec(rest) ?? [];
  const unit = encodedFile ? mock.find(id, decodeURIComponent(encodedFile))?.unit : undefined;
  const path = unit
    ? `${unit.folder}/${unit.file}`
    : rest === "files" ? (body.path as string) : `${body.folder as string}/${body.file as string}`;
  const sync = syncFor(path)!;
  await wait(900);
  const problem = repos.problem(sync);
  if (problem) {
    refuse(response, 502, "git", problem.message);
    return true;
  }
  const now = mock.textAt(id, path);
  if (method === "PUT" && unit) repos.meddle(id, path, now);
  const tip = repos.tip(id, path, now);
  const { hash = null, text = null } = body as { hash?: string | null; text?: string | null };
  if (hash === null ? tip !== null : tip === null || hashOf(tip) !== hash) {
    if (hash === null) refuse(response, 409, "exists", `${path} exists already`);
    else {
      const current = tip === null ? null : textOf(path, tip);
      json(response, 409, { code: "conflict", message: `${path} was changed in the repository meanwhile`, details: { current } });
    }
    return true;
  }
  if (method === "DELETE" && unit) {
    const users = machine.units.filter((other) => uses(other, unit));
    if (users.length > 0) {
      refuse(response, 409, "inUse", `${unit.file} is used by ${users.map((u) => u.file).join(", ")}`);
      return true;
    }
  }
  const files = move
    ? [{ path, text: null }, { path: `${body.folder as string}/${unit!.file}`, text: tip }]
    : [{ path, text: method === "DELETE" ? null : text }];
  const made = mock.commit(id, sync, files, message, async (id) => {
    const there = unit && mock.find(id, unit.file)?.unit;
    if (rest === "files") mock.write(id, path, method === "DELETE" ? null : text);
    else if (!unit) {
      await mock.create(id, body as unknown as Create);
      await mock.act(id, body.file as string, "start");
    } else if (!there) return;
    else if (move) mock.move(id, there, body.folder as string);
    else if (method === "DELETE") await mock.remove(id, there, body.own === true);
    else {
      mock.edit(id, there, text!);
      if (there.state?.sub === "running") await mock.act(id, there.file, "restart");
    }
  });
  json(response, 200, made);
  return true;
}

async function answer(mock: Mock, request: IncomingMessage, response: ServerResponse) {
  const path = new URL(request.url ?? "/", "http://mock").pathname;
  const route = `${request.method} ${path}`;
  if (route === "POST /api/session") {
    const { password } = JSON.parse(await read(request)) as { password: string };
    if (password === "wrong") return refuse(response, 401, "wrongPassword", "that isn't the password");
    mock.loggedIn = true;
    return response.writeHead(204).end();
  }
  if (!mock.loggedIn) return refuse(response, 401, "notLoggedIn", "please log in");
  if (route === "GET /api/session") return response.writeHead(204).end();
  if (route === "DELETE /api/session") {
    mock.loggedIn = false;
    mock.events.end();
    return response.writeHead(204).end();
  }
  if (route === "GET /api/events") return mock.events.add(response, [mock.snapshot()]);

  if (await answerGit(mock, request, response, route)) return;

  const again = /^POST \/api\/machines\/([^/]+)\/retry$/.exec(route)?.[1];
  if (again && (await mock.retry(decodeURIComponent(again)))) return response.writeHead(204).end();

  if (route === "POST /api/ssh/test") {
    return json(response, 200, await mock.test((JSON.parse(await read(request)) as SshAddress).ssh));
  }
  if (route === "POST /api/ssh/key") {
    await new Promise((done) => setTimeout(done, 500));
    return json(response, 200, KEY);
  }
  if (route === "PUT /api/ssh/key") {
    mock.trust((JSON.parse(await read(request)) as TrustKey).ssh);
    return response.writeHead(204).end();
  }
  if (route === "POST /api/machines") {
    const problem = await mock.add(JSON.parse(await read(request)) as AddMachine);
    return problem ? refuse(response, 409, "exists", problem) : response.writeHead(204).end();
  }
  const removed = /^DELETE \/api\/machines\/([^/]+)$/.exec(route)?.[1];
  if (removed) {
    await mock.forget(decodeURIComponent(removed));
    return response.writeHead(204).end();
  }
  const lingering = /^POST \/api\/machines\/([^/]+)\/linger$/.exec(route)?.[1];
  if (lingering) {
    const problem = await mock.linger(decodeURIComponent(lingering));
    return problem ? refuse(response, 500, "machine", problem) : response.writeHead(204).end();
  }

  const acted = /^POST \/api\/machines\/([^/]+)\/units\/([^/]+)\/actions$/.exec(route);
  if (acted) {
    const [id, name] = [acted[1]!, acted[2]!].map(decodeURIComponent) as [string, string];
    const { action } = JSON.parse(await read(request)) as ActionRequest;
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    if (there.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const problem = await mock.act(id, name, action);
    if (problem) return refuse(response, 409, "unitFailed", problem);
    return response.writeHead(204).end();
  }

  const used = /^GET \/api\/machines\/([^/]+)\/usage$/.exec(route);
  if (used) {
    const id = decodeURIComponent(used[1]!);
    if (mock.machine(id)?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const asked = new URL(request.url!, "http://mock").searchParams.getAll("file");
    return json(response, 200, mock.usage(id, asked));
  }
  if (route === "POST /api/actions") {
    const { action, units } = JSON.parse(await read(request)) as ActionsRequest;
    response.writeHead(200, { "content-type": "text/event-stream" });
    const each = units.map(async (unit) => {
      const message = await mock.act(unit.machine, unit.file, action);
      const problem = message && { code: "unitFailed", message, details: null };
      response.write(`data: ${JSON.stringify({ unit, problem })}\n\n`);
    });
    await Promise.all(each);
    return response.end();
  }

  if (route === "GET /api/settings") return json(response, 200, mock.settings);
  if (route.startsWith("PUT /api/settings/")) {
    const body = JSON.parse(await read(request)) as SetPassword & SetChecks & SetAuthor;
    await new Promise((done) => setTimeout(done, 500));
    if (route.endsWith("/password") && body.old === "wrong") return refuse(response, 401, "wrongPassword", "that isn't the password");
    if (route.endsWith("/checks")) mock.settings = { ...mock.settings, checkHours: body.hours };
    if (route.endsWith("/author")) {
      if (body.author && !body.author.email.includes("@")) {
        return refuse(response, 400, "badRequest", "git needs a name and an email address, without < and >");
      }
      mock.settings = { ...mock.settings, author: body.author ?? SETTINGS.author, ownAuthor: body.author !== null };
    }
    return response.writeHead(204).end();
  }

  if (route === "POST /api/updates/renew") {
    const { units } = JSON.parse(await read(request)) as RenewRequest;
    response.writeHead(200, { "content-type": "text/event-stream" });
    const each = [...new Set(units.map(({ machine }) => machine))].map(async (id) => {
      for (const { file } of units.filter(({ machine }) => machine === id)) {
        await mock.renew(id, file, (event) => response.write(`data: ${JSON.stringify(event)}\n\n`));
      }
    });
    await Promise.all(each);
    return response.end();
  }

  const active = /^GET \/api\/machines\/([^/]+)\/activity$/.exec(route);
  if (active) {
    const id = decodeURIComponent(active[1]!);
    if (mock.machine(id)?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    await new Promise((done) => setTimeout(done, 300));
    return json(response, 200, mock.happened(id));
  }

  const looked = /^(?:GET|POST) \/api\/machines\/([^/]+)\/units\/([^/]+)\/(look|generated|boot)$/.exec(route);
  if (looked) {
    const [id, name] = [looked[1]!, looked[2]!].map(decodeURIComponent) as [string, string];
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    if (there.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    await new Promise((done) => setTimeout(done, 200));
    if (looked[3] === "look") return json(response, 200, mock.look(id, there.unit));
    if (looked[3] === "generated") return json(response, 200, generated(there.unit));
    const { on } = JSON.parse(await read(request)) as SetAtBoot;
    const { text, hash } = detailsOf(there.unit);
    return json(response, 200, { text, hash, suggested: booting(text, on) } satisfies Suggestion);
  }

  if (route === "POST /api/updates/switch") {
    const { switches } = JSON.parse(await read(request)) as SwitchRequest;
    response.writeHead(200, { "content-type": "text/event-stream" });
    // Those of one machine come one after the other.
    const each = [...new Set(switches.map(({ machine }) => machine))].map(async (id) => {
      for (const one of switches.filter(({ machine }) => machine === id)) {
        await mock.switch(one, (event) => response.write(`data: ${JSON.stringify(event)}\n\n`));
      }
    });
    await Promise.all(each);
    return response.end();
  }

  const made = /^POST \/api\/machines\/([^/]+)\/units(?:\/([^/]+)\/check)?$/.exec(route);
  if (made) {
    const [id, name] = [made[1]!, made[2] ?? ""].map(decodeURIComponent) as [string, string];
    const body = JSON.parse(await read(request)) as CheckRequest | Create;
    const place = "place" in body ? body.place : { newIn: body.folder };
    if (typeof place === "object" && "newIn" in place) {
      const file = "file" in body ? body.file : name;
      const there = mock.find(id, file);
      if (mock.machine(id)?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
      if (there) return refuse(response, 409, "exists", `${there.unit.folder}/${file} exists already`);
      if (!/^[\w@-][\w@.-]*$/.test(file)) {
        const message = `"${file}" can't be used as a name: use letters, digits, '_', '-', '.' and '@'`;
        return refuse(response, 400, "badRequest", message);
      }
      if ("file" in body) {
        await mock.create(id, body);
        return response.writeHead(204).end();
      }
      await new Promise((done) => setTimeout(done, 300));
      return json(response, 200, check({ file, service: file.replace(/\.\w+$/, ".service") }, body.text));
    }
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    if (there.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const found = check(there.unit, body.text);
    if (place === "here") mock.meddle(id, there.unit);
    // What moves along is found there too.
    else if (/=\.\//.test(body.text.replace(/^EnvironmentFile=.*$/gm, ""))) found.changed = [there.unit.service];
    await new Promise((done) => setTimeout(done, 300));
    return json(response, 200, found);
  }

  const supplied = /^(POST|PUT|DELETE) \/api\/machines\/([^/]+)\/(secrets|variables|registries)(\/value)?$/.exec(route);
  if (supplied) {
    const [method, id, kind] = [supplied[1], decodeURIComponent(supplied[2]!), supplied[3]!];
    const machine = mock.machine(id);
    const body = JSON.parse(await read(request)) as Named & SetValue & RegistryLogin & LogOut;
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const { secrets = [], variables = [], logins = [] } = machine.supplies ?? {};
    const { name, value, registry } = body;
    const others = <T extends { name: string }>(all: T[]) => all.filter((one) => one.name !== name);
    if (supplied[4]) {
      await new Promise((done) => setTimeout(done, 300));
      const secret = secrets.find((one) => one.name === name);
      if (!secret) return refuse(response, 404, "notFound", `there is no secret ${name}`);
      return json(response, 200, { value: secret.value });
    }
    if (kind === "registries") {
      if (method === "POST" && body.password === "wrong") {
        await new Promise((done) => setTimeout(done, 1_000));
        const said = `podman login failed: Error: logging into "${registry}": invalid username/password`;
        return refuse(response, 500, "machine", said);
      }
      await mock.supply(id, (supplies) => {
        supplies.logins = logins.filter((one) => one.registry !== registry);
        if (method === "POST") supplies.logins.push({ registry, user: body.user, session: false, saved: true });
      });
      return response.writeHead(204).end();
    }
    const isSecret = kind === "secrets";
    const there = (isSecret ? secrets : variables).some((one) => one.name === name);
    if (method === "POST" && there) return refuse(response, 409, "exists", `there is a secret called ${name} already`);
    if (method === "POST" && !(isSecret ? /^[a-z0-9][\w.-]*$/i : /^[a-z_]\w*$/i).test(name)) {
      const allowed = isSecret ? "'_', '-' and '.'" : "'_', but no digit first";
      return refuse(response, 400, "badRequest", `"${name}" can't be used as a name: use letters, digits${isSecret ? ", " : " and "}${allowed}`);
    }
    await mock.supply(id, (supplies) => {
      const gone = method === "DELETE";
      if (isSecret) supplies.secrets = [...others(secrets), ...(gone ? [] : [{ name, value, changed: new Date().toISOString() }])];
      else supplies.variables = [...others(variables), ...(gone ? [] : [{ name, value, file: "50-sooth.conf", ours: true }])];
    });
    return response.writeHead(204).end();
  }

  const backed = /^(GET|POST|DELETE|PUT) \/api\/machines\/([^/]+)\/backups(?:\/(restore|folder))?$/.exec(route);
  if (backed) {
    const [method, id, more] = [backed[1], decodeURIComponent(backed[2]!), backed[3]];
    const machine = mock.machine(id);
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const { folder, files = [], problem = null } = machine.backups ?? {};
    if (method === "GET") {
      await new Promise((done) => setTimeout(done, 400));
      return json(response, 200, {
        folder: folder ?? "/home/me/sooth-backups", chosen: folder !== undefined, problem, free: problem ? null : 52.3e9, running: false, files: problem ? [] : files,
      } satisfies Backups);
    }
    const body = JSON.parse(await read(request)) as BackUp & Restore & BackupFolder;
    if (method === "PUT") {
      await new Promise((done) => setTimeout(done, 500));
      if (body.folder?.startsWith("/root")) return refuse(response, 500, "machine", `looking at the folder failed: mkdir: cannot create directory '${body.folder}': Permission denied`);
      if (body.folder && !body.folder.startsWith("/")) return refuse(response, 400, "badRequest", "the full path of a folder is needed, such as /mnt/disk/backups");
      machine.backups = { folder: body.folder ?? undefined, files: [] };
      return response.writeHead(204).end();
    }
    if (method === "DELETE") {
      machine.backups = { ...machine.backups, files: files.filter(({ file }) => file !== body.file) };
      return response.writeHead(204).end();
    }
    response.writeHead(200, { "content-type": "text/event-stream" });
    const send = (event: BackupEvent) => response.write(`data: ${JSON.stringify(event)}\n\n`);
    const restored = files.find(({ file }) => file === body.file);
    const from = more ? (body.first ? body.file : `no ${body.file}`) : undefined;
    send(await mock.backUp(id, restored ? [restored.volume] : body.volumes, send, from));
    return response.end();
  }

  const measured = /^GET \/api\/machines\/([^/]+)\/volumes\/([^/]+)\/size$/.exec(route);
  if (measured) {
    await new Promise((done) => setTimeout(done, 1_200));
    return json(response, 200, { size: measured[2] === "nextcloud-html" ? null : 231e6 });
  }

  const timed = /^GET \/api\/machines\/([^/]+)\/timers$/.exec(route);
  if (timed) {
    const machine = mock.machine(decodeURIComponent(timed[1]!));
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    return json(response, 200, [...(machine.timers ?? []), ...(machine.syncs ?? []).flatMap((sync) => timerOf(sync) ?? [])]);
  }

  const left = /^GET \/api\/machines\/([^/]+)\/v1$/.exec(route);
  if (left) {
    const machine = mock.machine(decodeURIComponent(left[1]!));
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const { ports, syncs } = machine.v1 ?? { ports: [], syncs: [] };
    const isKnown = ({ file, port }: FromV1["ports"][number]) => {
      const unit = machine.units.find((unit) => unit.file === file);
      const known = unit ? portsOf(machine.units, unit).ports : [];
      return !unit || known.some(({ container, protocol }) => `${container}/${protocol}` === port);
    };
    return json(response, 200, {
      ports: ports.filter((port) => !isKnown(port)),
      syncs: syncs.filter(({ folder }) => !machine.syncs?.some((sync) => sync.folder === folder)),
    } satisfies FromV1);
  }

  const synced = /^(GET|POST|PUT|DELETE) \/api\/machines\/([^/]+)\/syncs(?:\/(key|[^/]+\.container)(\/run)?)?$/.exec(route);
  if (synced) {
    const [method, id, file, now] = [synced[1], decodeURIComponent(synced[2]!), synced[3] && decodeURIComponent(synced[3]), synced[4]];
    const machine = mock.machine(id);
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    if (method === "GET") return json(response, 200, mock.syncs(id));
    const { secrets = [] } = machine.supplies ?? {};
    if (file === "key") {
      const { secret, new: isNew } = JSON.parse(await read(request)) as SyncKey;
      if (!isNew && !/key/.test(secret)) {
        return refuse(response, 500, "machine", "reading the key failed: Load key \"/dev/stdin\": error in libcrypto");
      }
      if (isNew) await mock.supply(id, (s) => (s.secrets = [...secrets, { name: secret, value: "made up", changed: new Date().toISOString() }]));
      const half = createHash("sha256").update(secret).digest("base64").replace(/=/g, "");
      return json(response, 200, { key: `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI${half} ${secret}` });
    }
    const there = machine.syncs?.find((sync) => sync.file === file);
    if (file && !there) return refuse(response, 404, "notFound", `there is no sync called ${file}`);
    if (there && now) {
      await mock.sync(id, there);
      return response.writeHead(204).end();
    }
    const body = JSON.parse(await read(request)) as AddSync & RemoveSync;
    await new Promise((done) => setTimeout(done, 600));
    if (there && method === "DELETE") {
      await mock.removeSync(id, there, body.containers);
      return response.writeHead(204).end();
    }
    const { schedule, remote, branch, path, secret } = body satisfies SetSync;
    if (!/^(https?|ssh):\/\/[^/]+\/.|^[^/:]+:[^:]/.test(remote)) {
      return refuse(response, 400, "badRequest", "the address has to look like https://example.com/me/files.git or git@example.com:me/files.git");
    }
    const at = schedule.what === "calendar" ? schedule.at : schedule.what === "keep" ? there?.at : undefined;
    const wanted = { remote: remote.trim(), branch: branch.trim(), path: path.trim(), secret, at };
    if (there) mock.setSync(id, Object.assign(there, wanted));
    else {
      const { folder } = body;
      if (machine.units.some((unit) => `${unit.folder}/`.startsWith(`${folder}/`))) {
        return refuse(response, 409, "exists", `there is already a folder ${folder} with something in it`);
      }
      mock.setSync(id, { ...wanted, file: `${folder.replace(/\//g, "-")}-sync.container`, folder, commit: null, failures: [] });
    }
    return response.writeHead(204).end();
  }

  const updated = /^(GET|PUT|POST) \/api\/machines\/([^/]+)\/updates(?:\/(check|run|timer))?$/.exec(route);
  if (updated) {
    const machine = mock.machine(decodeURIComponent(updated[2]!));
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const updater = mock.updater(machine);
    if (updated[1] === "GET") return json(response, 200, updater.answer());
    await new Promise((done) => setTimeout(done, 500));
    if (updated[3] === "check") updater.check();
    if (updated[3] === "run") void updater.run();
    if (updated[3] === "timer") {
      const { on } = JSON.parse(await read(request)) as SetUpdateTimer;
      machine.updates = { ...machine.updates, on };
    }
    return response.writeHead(204).end();
  }

  const followed = /^(GET|POST) \/api\/machines\/([^/]+)\/units\/([^/]+)\/(series|updates)$/.exec(route);
  if (followed) {
    const [id, name] = [followed[2]!, followed[3]!].map(decodeURIComponent) as [string, string];
    const there = mock.find(id, name);
    if (there?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const { image, text } = there.unit;
    if (followed[4] === "series") {
      const tag = new URL(request.url!, "http://mock").searchParams.get("tag");
      const about = TAGS[image ?? ""];
      await new Promise((done) => setTimeout(done, 700));
      return json(response, 200, { newest: about?.follow?.find((one) => one.tag === tag)?.newest, same: !about?.stale });
    }
    const { tag, auto, wait } = JSON.parse(await read(request)) as WantedUpdates;
    let suggested = tag ? text.replace(/^(Image=.*:).*$/m, `$1${tag}`) : text;
    if (auto) suggested = suggested.replace(/^Image=.*$/m, "$&\nAutoUpdate=registry");
    if (wait) suggested = suggested.replace(/^Image=.*$/m, "$&\nNotify=healthy");
    if (auto === false) suggested = suggested.replace(/^AutoUpdate=.*\n/m, "");
    return json(response, 200, { file: name, text, hash: detailsOf(there.unit).hash, suggested } satisfies UpdateSuggestion);
  }

  const alerts = /^(GET|PUT|DELETE|POST) \/api\/machines\/([^/]+)\/alerts(\/test)?$/.exec(route);
  if (alerts) {
    const machine = mock.machine(decodeURIComponent(alerts[2]!));
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const off: Alerts = { state: "off", to: null, curl: true };
    const now = machine.alerts ?? off;
    if (alerts[1] === "GET") return json(response, 200, now);
    const body = alerts[1] === "PUT" ? (JSON.parse(await read(request)) as SetAlerts) : undefined;
    await new Promise((done) => setTimeout(done, 700));
    if (alerts[3] && now.to?.host.includes("wrong")) {
      return refuse(response, 500, "machine", "sending a test failed: curl: (22) The requested URL returned error: 403");
    }
    if (alerts[1] === "DELETE") {
      for (const path of Object.keys(alertFiles())) mock.write(machine.id, path, null);
      machine.alerts = off;
    }
    if (body) {
      const to = body.to;
      const [, host, topic] = /^https?:\/\/([^/\s]+)(?:\/(\S+))?$/.exec(to?.url.trim() ?? "") ?? [];
      if (to && !host) return refuse(response, 400, "badRequest", "the address has to begin with https:// or http://, and have no spaces or quotes");
      if (to?.kind === "ntfy" && !topic) return refuse(response, 400, "badRequest", "the address has to end in a topic, such as https://ntfy.sh/my-topic");
      for (const [path, text] of Object.entries(alertFiles())) mock.write(machine.id, path, text);
      machine.alerts = { ...now, state: "on", to: to ? { kind: to.kind, host: host!, token: !!to.token } : now.to };
    }
    return response.writeHead(204).end();
  }

  const defaults = /^GET \/api\/machines\/([^/]+)\/defaults$/.exec(route);
  if (defaults) {
    const machine = mock.machine(decodeURIComponent(defaults[1]!));
    return machine ? json(response, 200, defaultsOf(machine)) : refuse(response, 404, "notFound", "there is no such machine");
  }

  const beside = /^(GET|POST|PUT|DELETE) \/api\/machines\/([^/]+)\/(?:units\/([^/]+)\/env|(files|folders)(\/check|\/move)?)$/.exec(route);
  if (beside) {
    const [method, id] = [beside[1], decodeURIComponent(beside[2]!)];
    const machine = mock.machine(id);
    if (machine?.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const files = machine.files ?? {};
    const body: unknown = method === "GET" ? null : JSON.parse(await read(request));
    await new Promise((done) => setTimeout(done, method === "GET" ? 50 : 500));
    const done = () => response.writeHead(204).end();
    const changed = (current: FileText | null) => {
      const message = "the file has changed in the meantime";
      json(response, 409, { code: "conflict", message, details: { current } satisfies Conflict });
    };
    if (beside[3]) {
      const unit = mock.find(id, decodeURIComponent(beside[3]))!.unit;
      const own = besides(unit.folder, unit.file.replace(/\.\w+$/, ".env"));
      if (method === "GET") {
        const all = envOf(unit).map(({ written, path }): EnvFile => {
          const text = path === null ? undefined : files[path];
          return {
            written,
            path,
            place: path ? `/home/me/.config/containers/systemd/${path}` : written,
            file: path && text !== undefined ? textOf(path, text) : null,
            missing: path !== null && text === undefined,
            usedBy: path ? envUsers(machine, unit, path) : [],
            inQuadlet: true,
          };
        });
        return json(response, 200, { files: all, quadlet: hashOf(unit.text), new: unit.problems.length > 0 ? null : own, there: files[own] !== undefined } satisfies EnvFiles);
      }
      if (method === "POST") {
        const { text, hash } = body as AddEnv;
        if (hash !== hashOf(unit.text)) return changed(detailsOf(unit));
        if (files[own] !== undefined) return refuse(response, 409, "exists", `${own} exists already`);
        mock.write(id, own, text);
        const line = `EnvironmentFile=./${own.split("/").at(-1)}\n`;
        mock.edit(id, unit, unit.text.replace(/(\[Container\]\n(?:[^[\n].*\n)*)/, `$1${line}`));
        return done();
      }
      const { written, hash } = body as RemoveEnv;
      const { path } = envOf(unit).find((env) => env.written === written)!;
      if (path && hash && envUsers(machine, unit, path).length === 0) mock.write(id, path, null);
      const words = (line: string) => line.split(/\s+/).filter((word) => word !== written);
      const text = unit.text.replace(/^EnvironmentFile=(.*)\n/gm, (_, line: string) =>
        words(line).length > 0 ? `EnvironmentFile=${words(line).join(" ")}\n` : "",
      );
      mock.edit(id, unit, text);
      return done();
    }
    if (beside[4] === "folders") {
      const { folder, to } = body as RenameFolder & RemoveFolder;
      if (method === "DELETE") mock.removeFolder(id, folder);
      else if (folderOf(machine).folders.includes(to)) return refuse(response, 409, "exists", `${to} exists already`);
      else if (!/^[\w-][\w./-]*$/.test(to)) {
        return refuse(response, 400, "badRequest", `"${to}" can't be used as a folder: use letters, digits, '_', '-' and '.'`);
      } else if (beside[5] === "/check") {
        // As if someone had written the whole path there.
        const changed = folder === "home" ? ["node-red.service"] : [];
        return json(response, 200, { problems: [], errors: [], warnings: [], lost: [], changed } satisfies Check);
      } else mock.rename(id, folder, to);
      return done();
    }
    const { path } = body as RemoveFile;
    const there = files[path];
    if (beside[5] === "/check") {
      const { text, new: isNew } = body as CheckFile;
      if (isNew && there !== undefined) return refuse(response, 409, "exists", `${path} exists already`);
      if (isNew && !/\/[\w-][\w.-]*$/.test(path)) {
        return refuse(response, 400, "badRequest", `"${path.split("/").at(-1)!.slice(0, -5)}" can't be used as a name: use letters, digits, '_', '-', '.' and '@'`);
      }
      const { problems } = textOf(path, text);
      const found = check({ file: path, service: "" }, text);
      return json(response, 200, path.endsWith(".conf") ? { ...found, lost: [] } : { ...found, problems, errors: [], warnings: [], lost: [] });
    }
    const { hash } = body as SaveFile;
    if (hash === null && there !== undefined) return refuse(response, 409, "exists", `${path} exists already`);
    if (hash !== null && (there === undefined || hashOf(there) !== hash)) {
      return changed(there === undefined ? null : textOf(path, there));
    }
    mock.write(id, path, method === "DELETE" ? null : (body as SaveFile).text);
    return done();
  }

  const filed = /^(DELETE|POST) \/api\/machines\/([^/]+)\/units\/([^/]+?)(\/move)?$/.exec(route);
  if (filed && (filed[1] === "POST") === (filed[4] !== undefined)) {
    const [id, name] = [filed[2]!, filed[3]!].map(decodeURIComponent) as [string, string];
    const body = JSON.parse(await read(request)) as Move | Remove;
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    if (there.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    await new Promise((done) => setTimeout(done, 600));
    if ("folder" in body) mock.move(id, there.unit, body.folder);
    else {
      const users = mock.machine(id)!.units.filter((other) => uses(other, there.unit));
      if (users.length > 0) {
        return refuse(response, 409, "inUse", `${name} is used by ${users.map((u) => u.file).join(", ")}`);
      }
      await mock.remove(id, there.unit, body.own);
    }
    return response.writeHead(204).end();
  }

  const saved = /^PUT \/api\/machines\/([^/]+)\/units\/([^/]+)$/.exec(route);
  if (saved) {
    const [id, name] = [saved[1]!, saved[2]!].map(decodeURIComponent) as [string, string];
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    if (there.link.state !== "online") return refuse(response, 409, "offline", "this machine is offline");
    const current = await mock.save(id, name, JSON.parse(await read(request)) as Save);
    if (!current) return response.writeHead(204).end();
    const message = "the file has changed in the meantime";
    return json(response, 409, { code: "conflict", message, details: { current } satisfies Conflict });
  }

  const answers = /^POST \/api\/machines\/([^/]+)\/units\/([^/]+)\/answers$/.exec(route);
  if (answers) {
    const [id, name] = [answers[1]!, answers[2]!].map(decodeURIComponent) as [string, string];
    const there = mock.find(id, name);
    if (!there) return refuse(response, 404, "notFound", `there is no ${name} on ${id}`);
    const { port, answers: yes } = JSON.parse(await read(request)) as Answers;
    if (!/^[1-9]\d*(-\d+)?\/(tcp|udp|sctp)$/.test(port)) return refuse(response, 400, "badRequest", `"${port}" isn't a port`);
    const { text, hash, problems } = detailsOf(there.unit);
    if (problems.length > 0) {
      return refuse(response, 400, "badRequest", `the file has to be fixed first: line ${problems[0]!.line}: ${problems[0]!.message}`);
    }
    const line = `ExposeHostPort=${port.replace("/tcp", "")}\n`;
    if (yes === text.includes(line)) return refuse(response, 400, "badRequest", `${name} ${yes ? "says" : "doesn't say"} so already`);
    const suggested = yes ? text.replace("\n\n[Install]", `\n${line}\n[Install]`) : text.replace(line, "");
    return json(response, 200, { text, hash, suggested } satisfies Suggestion);
  }

  const unit = /^GET \/api\/machines\/([^/]+)\/units\/([^/]+)(\/logs)?$/.exec(route);
  const [machine, file] = [unit?.[1], unit?.[2]].map((part) => decodeURIComponent(part ?? ""));
  const found = unit && mock.find(machine!, file!);
  if (!found) return refuse(response, 404, "notFound", `the mock has nothing at ${route}`);
  if (!unit[3]) {
    const units = mock.machine(machine!)!.units;
    const files = (which: (other: MockUnit) => boolean) => units.filter(which).map((other) => other.file);
    return json(response, 200, {
      ...detailsOf(found.unit),
      uses: files((other) => uses(found.unit, other)),
      usedBy: files((other) => uses(other, found.unit)),
      dropIns: dropInsOf(mock.machine(machine!)!, found.unit).map((path) => ({
        path,
        ...textOf(path, mock.machine(machine!)!.files![path]!),
        shared: !path.includes(`${found.unit.file}.d/`),
      })),
      own: ownOf(mock.machine(machine!)!, found.unit),
    } satisfies UnitDetails);
  }
  const failed = (message: string): LogEvent[] => [{ type: "failed", message }];
  const { link, journal } = found;
  const first =
    link.state !== "online"
      ? failed("this machine is offline")
      : found.unit.log === "unreadable"
        ? failed("journalctl --user failed: No journal files were opened due to insufficient permissions.")
        : journal.lines.length > 0
          ? [{ type: "lines" as const, lines: journal.lines }]
          : [];
  journal.streams.add(response, first);
}

export function mockServer(name = "full"): Plugin {
  if (!Object.hasOwn(SCENARIOS, name)) {
    throw new Error(`There is no scenario "${name}", only ${Object.keys(SCENARIOS).join(", ")}.`);
  }
  return {
    name: "sooth-mock",
    apply: "serve",
    configureServer(server) {
      const mock = new Mock(name as Scenario);
      server.httpServer?.once("close", () => mock.stop());
      server.middlewares.use((request, response, next) => {
        if (!request.url?.startsWith("/api/")) return next();
        answer(mock, request, response).catch(next);
      });
    },
  };
}
