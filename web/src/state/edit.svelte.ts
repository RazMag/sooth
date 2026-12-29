import { addEnv, checkFile, checkUnit, createUnit, lookInGit, Problem, saveFile, saveUnit } from "../api/client.ts";
import type { Check, Committed, Conflict, FileText, InGit, MachineDefault, Suggestion } from "../api/types.ts";
import { machineHref, NEW, router, unitHref, unitOf, type UnitAddress } from "../router.svelte.ts";
import { syncedFolder, syncOf } from "../syncs.ts";
import { machines } from "./machines.svelte.ts";

/** How long nothing has to be typed before the text is checked. */
const PAUSE = 500;

interface Checked {
  text: string;
  result?: Check;
  /** Why it couldn't be checked. */
  problem?: Error;
}

/** A file beside a quadlet. */
export interface Beside {
  what: "env" | "dropIn";
  /** Inside the quadlet folder. */
  path: string;
  /** For a new env file: the hash of the quadlet, which gets a line for it. */
  quadlet?: string;
}

/** One that is about many quadlets. */
interface Shared extends Pick<MachineDefault, "path" | "kind" | "beginning"> {
  what: "default";
  quadlet?: undefined;
}

/** What git has of the file that is being edited, in a folder that comes from there. */
export interface FromGit {
  folder: string;
  /** The quadlet of the sync. */
  sync: string;
  /** Undefined until the server with the repository has answered. */
  found?: InGit;
  /** Why it couldn't even be asked. */
  problem?: Error;
}

/** The tab each kind of file is edited in. */
const TAB = { env: "env", dropIn: "drop-ins", default: "defaults" };

/** The one file that is unlocked, or new. It's kept here rather than in the page, so that
 *  nothing is lost if one has to log in again in between. */
class Edit {
  #at = $state.raw<UnitAddress>();
  #folder = $state.raw<string>();
  #beside = $state.raw<Beside | Shared>();
  #new = $state(false);
  #harmless = $state.raw<string>();
  #checked = $state.raw<Checked>();
  #timer: ReturnType<typeof setTimeout> | undefined;
  #checking = false;
  #git = $state.raw<FromGit>();
  /** Texts the file had before. The page can hear of them late. */
  #past = new Set<string>();

  /** What the text is compared with, and what the file has to be to be replaced. */
  base = $state.raw({ text: "", hash: "" });
  text = $state("");
  step = $state<"write" | "review">("write");
  saving = $state(false);
  failure = $state.raw<Error>();
  /** What the file says now if someone else has changed it, or null if it's gone. */
  newer = $state.raw<FileText | null>();
  /** Someone tried to leave. */
  held = $state(false);
  /** For the commit. */
  message = $state("");
  /** What was committed, once it's saved. */
  commit = $state.raw<Committed>();
  /** The text began with the repository's version, because the machine has another one. */
  ahead = $state(false);
  /** Goes up when the text was replaced by another one than what was typed. */
  opened = $state(0);

  readonly changed = $derived(this.#at !== undefined && this.text !== this.base.text);
  readonly at = $derived(this.#at);
  /** Undefined if it's the quadlet itself. */
  readonly beside = $derived(this.#beside);
  /** Undefined if its folder doesn't come from git. */
  readonly git = $derived(this.#git);
  /** Whether saving it makes a commit. An env file can be only on the machine. */
  readonly inGit = $derived(this.#git !== undefined && (this.#beside?.what !== "env" || !!this.#git.found?.file));
  /** Whether nobody knows yet what the repository has. */
  readonly looking = $derived(this.#git !== undefined && !this.#git.found && !this.#git.problem);
  /** Where a new quadlet goes. Undefined for any other file. */
  readonly folder = $derived(this.#folder);
  readonly isNew = $derived(this.#new);
  /** What the review compares with. */
  readonly before = $derived(this.isNew ? "" : this.base.text);
  /** Whether what runs is the same without a restart. */
  readonly harmless = $derived(this.text === this.#harmless);
  /** A new file is worth creating as it was suggested. */
  readonly reviewable = $derived(this.changed || this.isNew);
  /** Only what is about the text as it is now. */
  readonly checked = $derived(this.#checked?.text === this.text ? this.#checked : undefined);

  constructor() {
    router.guard = (to) => this.#mayLeave(to);
    addEventListener("beforeunload", (event) => {
      if (this.changed) event.preventDefault();
    });
  }

  /** Whether it's one of the unit's files. */
  isOf(unit: UnitAddress): boolean {
    return this.#at !== undefined && unitHref(this.#at) === unitHref(unit);
  }

  /** Whether it's this file: the quadlet, or the one with that path. */
  is(unit: UnitAddress, path?: string): boolean {
    return this.isOf(unit) && this.#beside?.path === path;
  }

  begin(unit: UnitAddress, file: Pick<FileText, "text" | "hash">, beside?: Beside) {
    this.#open(unit, file, beside);
  }

  /** Begins with a change that sooth suggests, and its review. `harmless` is
   *  one that what runs doesn't notice. */
  suggest(unit: UnitAddress, { text, hash, suggested }: Suggestion, { harmless = true, message }: { harmless?: boolean; message?: string } = {}) {
    this.begin(unit, { text, hash });
    if (message) this.message = message;
    this.text = suggested;
    if (harmless) this.#harmless = suggested;
    this.review();
  }

  /** Begins a quadlet that doesn't exist yet. `text` is a suggestion. */
  create(unit: UnitAddress, folder: string, text: string) {
    this.#open(unit, { text, hash: "" }, undefined, folder, true);
  }

  /** The same for a file beside one. */
  createBeside(unit: UnitAddress, beside: Beside, text: string) {
    this.#open(unit, { text, hash: "" }, beside, undefined, true);
  }

  /** A machine's defaults belong to no quadlet: their own path stands for it. */
  beginDefault(machine: string, { path, kind, beginning, ...file }: MachineDefault) {
    this.#open({ machine, file: path }, file, { what: "default", path, kind, beginning });
  }

  createDefault(machine: string, { path, kind, beginning }: Omit<Shared, "what">, text: string) {
    const beside = { what: "default", path, kind, beginning } as const;
    this.#open({ machine, file: path }, { text, hash: "" }, beside, undefined, true);
  }

  #open(
    unit: UnitAddress,
    { text, hash }: Pick<FileText, "text" | "hash">,
    beside?: Beside | Shared,
    folder?: string,
    isNew = false,
  ) {
    this.close();
    this.#at = unit;
    this.#beside = beside;
    this.#folder = folder;
    this.#new = isNew;
    this.base = { text, hash };
    this.text = text;
    this.commit = undefined;
    const path = beside?.path ?? (folder ? `${folder}/${unit.file}` : this.#pathOf(unit));
    this.message = `${isNew ? "Add" : "Change"} ${path.split("/").at(-1)}`;
    void this.look();
    void this.#check();
  }

  #pathOf({ machine, file }: UnitAddress): string {
    const unit = machines.all.find(({ id }) => id === machine)?.units.find((unit) => unit.file === file);
    return unit?.folder ? `${unit.folder}/${file}` : file;
  }

  /** Asks the repository what it has, if the file is from one. */
  async look() {
    const at = this.#at!;
    const path = this.#beside?.path ?? (this.#folder ? `${this.#folder}/${at.file}` : this.#pathOf(at));
    const machine = machines.all.find(({ id }) => id === at.machine);
    const folder = machine && syncedFolder(machine, path);
    if (folder === undefined) return;
    const git = { folder, sync: syncOf(machine!, folder)!.file };
    this.#git = git;
    let found: Partial<FromGit>;
    try {
      found = { found: await lookInGit(at.machine, path) };
    } catch (e) {
      found = { problem: e as Error };
    }
    // Something else is being edited by now.
    if (this.#git !== git) return;
    this.#git = { ...git, ...found };
    if (found.found?.reached && !this.isNew) this.#compare(found.found.file);
  }

  /** What counts is what the repository has. The machine can be behind. */
  #compare(there: FileText | null) {
    if (there?.hash === this.base.hash) return;
    if (!there) {
      // An env file is often only on the machine.
      if (this.#beside?.what !== "env") this.newer = null;
    } else if (this.changed) this.#differs(there);
    else {
      this.base = { text: there.text, hash: there.hash };
      this.text = there.text;
      this.ahead = true;
      this.opened++;
      void this.#check();
    }
  }

  close() {
    clearTimeout(this.#timer);
    this.#past.clear();
    this.#at = this.#beside = this.#folder = this.#checked = this.#harmless = this.#git = this.failure = this.newer = undefined;
    this.#new = false;
    this.base = { text: "", hash: "" };
    this.text = "";
    this.step = "write";
    this.saving = this.held = this.ahead = false;
  }

  change(text: string) {
    this.text = text;
    this.held = false;
    this.failure = undefined;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#check(), PAUSE);
  }

  review() {
    if (!this.reviewable) return;
    this.held = false;
    this.step = "review";
    clearTimeout(this.#timer);
    // It may work this time.
    if (this.#checked?.problem) this.#checked = undefined;
    void this.#check();
  }

  back() {
    this.step = "write";
    this.failure = undefined;
  }

  /** What the page has just read, or null if the file is gone. */
  seen(now: FileText | null) {
    // What it's compared with is in the repository then.
    if (this.inGit) return;
    if (!this.#at || this.isNew || this.saving || (now && this.#past.has(now.hash))) return;
    if (now?.hash === this.base.hash) this.newer = undefined;
    else this.#differs(now);
  }

  #differs(now: FileText | null) {
    this.newer = now;
    // Someone else had the same idea.
    if (now?.text === this.text) this.rebase();
  }

  /** Goes on with one's own text, in place of what the file says now. */
  rebase() {
    if (!this.newer) return;
    this.#past.add(this.base.hash);
    this.#past.delete(this.newer.hash);
    this.base = { text: this.newer.text, hash: this.newer.hash };
    this.newer = this.#harmless = undefined;
    this.failure = undefined;
    // What podman already complains about may be something else now.
    this.#checked = undefined;
    void this.#check();
  }

  /** True once it's written. `failure` can be set all the same: systemd may not
   *  have read it. */
  async save(): Promise<boolean> {
    const at = this.#at;
    if (!at || this.saving) return false;
    this.saving = true;
    this.held = false;
    this.failure = undefined;
    try {
      this.commit = await this.#write(at);
      return true;
    } catch (e) {
      const problem = e as Error;
      const code = problem instanceof Problem ? problem.code : undefined;
      if (code === "conflict") {
        const { current } = (problem as Problem).details as Conflict;
        // An earlier attempt whose answer got lost.
        if (current?.text === this.text && !this.inGit) return true;
        this.#differs(current);
        return false;
      }
      this.failure = problem;
      return code === "notReloaded";
    } finally {
      this.saving = false;
    }
  }

  async #write({ machine, file }: UnitAddress): Promise<Committed | undefined> {
    const { text } = this;
    const message = this.inGit ? this.message : undefined;
    const { hash } = this.base;
    if (this.#folder !== undefined) return createUnit(machine, { file, folder: this.#folder, text, message });
    if (!this.#beside) return saveUnit(machine, file, text, hash, message);
    const { path, quadlet } = this.#beside;
    if (quadlet) {
      await addEnv(machine, file, text, quadlet);
      return;
    }
    return saveFile(machine, { path, text, hash: this.isNew ? null : hash, message });
  }

  #try({ machine, file }: UnitAddress, text: string): Promise<Check> {
    const place = this.#folder === undefined ? "here" : { newIn: this.#folder };
    if (!this.#beside) return checkUnit(machine, file, text, place);
    // What is new was looked at before: an env file isn't named anywhere yet.
    return checkFile(machine, { path: this.#beside.path, text, new: false });
  }

  /** One at a time: each is some work for the machine. */
  async #check() {
    const at = this.#at;
    if (this.#checking || !at || this.checked) return;
    const { text } = this;
    this.#checking = true;
    let checked: Checked;
    try {
      checked = { text, result: await this.#try(at, text) };
    } catch (e) {
      checked = { text, problem: e as Error };
    }
    this.#checking = false;
    if (this.#at === at) this.#checked = checked;
    // It has gone on meanwhile.
    if (this.#at && (this.#at !== at || this.text !== text)) void this.#check();
  }

  #mayLeave(to: URL): boolean {
    if (!this.#at) return true;
    const unit = unitOf(to.pathname);
    const tab = this.#beside ? TAB[this.#beside.what] : null;
    const there =
      this.#beside?.what === "default"
        ? to.pathname === machineHref(this.#at.machine)
        : unit !== null && this.isOf(unit);
    const stays = this.#folder !== undefined ? to.pathname === NEW : there && to.searchParams.get("tab") === tab;
    if (stays) return true;
    if (this.changed || this.saving) {
      this.held = true;
      return false;
    }
    this.close();
    return true;
  }
}

export const edit = new Edit();
