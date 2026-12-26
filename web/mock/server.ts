// Answers `/api` in place of sooth, with the machines from data.ts. Only for
// `just mock`: nothing of this gets into a build.
//
// Any password logs in, except "wrong".

import { createHash } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";
import type { Plugin } from "vite";
import type {
  Action, ActionRequest, ActionsRequest, Check, CheckRequest, Conflict, Create, ErrorCode, Event, FileText, Link, LogEvent, LogLine,
  Machine, Move, Problem, Remove, Save, Unit, UnitDetails, UnitState, Update, Usage,
} from "../src/api/types.ts";
import { about, type MockMachine, type MockUnit, type Scenario, SCENARIOS, unit as newUnit } from "./data.ts";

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
  rev: number;
  journals: Map<string, Journal>;
}

class Mock {
  readonly events = new Streams<Event>();
  readonly #machines: Live[];
  readonly #timers: NodeJS.Timeout[] = [];
  loggedIn = true;

  constructor(scenario: Scenario) {
    this.#machines = SCENARIOS[scenario]().map((mock: MockMachine) => ({
      mock,
      tries: 0,
      rev: 1,
      journals: new Map(mock.units.map((unit) => [unit.file, new Journal(unit)])),
    }));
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
        rev,
        link: mock.link,
        facts: mock.facts,
        units: mock.units.map(sent),
        folder: folderOf(mock),
      };
    });
    return { type: "snapshot", machines };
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
    if (++machine.tries >= 2 && mock.solved && mock.link.state !== "online") {
      mock.link = ONLINE;
      mock.facts = mock.solved;
      this.#update(machine, { link: mock.link, facts: mock.facts });
    }
    return true;
  }

  /** Writes the file, and says what is in it if it isn't the one that was edited. */
  async save(machineId: string, file: string, { text, hash }: Save): Promise<FileText | null> {
    await new Promise((done) => setTimeout(done, 600));
    const { unit } = this.find(machineId, file)!;
    if (detailsOf(unit).hash !== hash) return detailsOf(unit);
    this.#write(machineId, unit, text);
    return null;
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
    // An emptied folder stays.
    if (unit.folder) (machine.mock.emptyFolders ??= []).push(unit.folder);
    unit.folder = folder;
    this.#update(machine, { units: [sent(unit)], folder: folderOf(machine.mock) });
  }

  async remove(id: string, unit: MockUnit) {
    const machine = this.#machines.find(({ mock }) => mock.id === id)!;
    if (unit.state?.active === "active") await this.act(id, unit.file, "stop");
    machine.mock.units = machine.mock.units.filter((other) => other !== unit);
    machine.journals.delete(unit.file);
    if (unit.folder) (machine.mock.emptyFolders ??= []).push(unit.folder);
    this.#update(machine, { removed: [unit.file], folder: folderOf(machine.mock) });
  }

  #meddled = false;
  meddle(machineId: string, unit: MockUnit) {
    if (this.#meddled || machineId !== "vps" || unit.file !== MEDDLED) return;
    this.#meddled = true;
    const more = "# Added by someone else.\nPublishPort=8443:443\n";
    setTimeout(() => this.#write(machineId, unit, unit.text.replace("\n\n[Install]", `\n${more}\n[Install]`)), 6_000);
  }

  #write(machineId: string, unit: MockUnit, text: string) {
    const { errors, problems } = check(unit, text);
    unit.text = text;
    unit.problems = problems;
    Object.assign(unit, about(text));
    unit.image = /^Image=(.*)$/m.exec(text)?.[1] ?? null;
    if (unit.state) unit.state = { ...unit.state, loaded: errors.length + problems.length === 0 };
    this.#update(this.#machines.find(({ mock }) => mock.id === machineId)!, { units: [sent(unit)] });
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
      this.#update(machine, { units: [sent(unit)] });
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
      return null;
    }
    if (!(await become("activating", "start", file === SLOW ? 20_000 : 1_500))) return null;
    journal.begin();
    this.#started.set(unit, Date.now());
    if (!(await become("active", "running", 1_000)) || file !== HOPELESS) return null;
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
      this.#update(machine, { units: [sent(unit)] });
    }
  }
}

const hashOf = (text: string) => createHash("sha256").update(text).digest("hex");
const detailsOf = ({ text, problems }: MockUnit): FileText => ({ text, problems, hash: hashOf(text) });

function folderOf(mock: MockMachine): Machine["folder"] {
  const folders = mock.units.map((unit) => unit.folder).filter((folder) => folder !== "");
  const all = new Set([...folders, ...(mock.emptyFolders ?? [])]);
  return { folders: [...all].sort(), dropIns: [], notText: [], ignored: [] };
}

/** Whether the text of one names the file of the other. */
const uses = (one: MockUnit, other: MockUnit) =>
  one !== other && one.text.split(/[\n=,:]/).includes(other.file);

const KEYS =
  "Image ContainerName Pod PublishPort Volume Network Environment EnvironmentFile Secret Label AutoUpdate Exec HealthCmd Notify User UserNS Pull Yaml Driver ServiceName ImageTag SetWorkingDirectory".split(" ");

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
function sent({ text: _, problems: __, log: ___, ...unit }: MockUnit): Unit {
  return unit;
}

function json(response: ServerResponse, status: number, body: unknown) {
  response.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
  response.end(JSON.stringify(body));
}

function refuse(response: ServerResponse, status: number, code: ErrorCode, message: string) {
  json(response, status, { code, message, details: null });
}

async function read(request: IncomingMessage): Promise<string> {
  let text = "";
  for await (const chunk of request) text += chunk;
  return text;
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

  const again = /^POST \/api\/machines\/([^/]+)\/retry$/.exec(route)?.[1];
  if (again && (await mock.retry(decodeURIComponent(again)))) return response.writeHead(204).end();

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
    else if (body.text.includes("=./")) found.changed = [there.unit.service];
    await new Promise((done) => setTimeout(done, 300));
    return json(response, 200, found);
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
      await mock.remove(id, there.unit);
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
