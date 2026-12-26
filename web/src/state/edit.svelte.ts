import { checkUnit, createUnit, Problem, saveUnit } from "../api/client.ts";
import type { Check, Conflict, FileText } from "../api/types.ts";
import { NEW, router, unitHref, unitOf, type UnitAddress } from "../router.svelte.ts";

/** How long nothing has to be typed before the text is checked. */
const PAUSE = 500;

interface Checked {
  text: string;
  result?: Check;
  /** Why it couldn't be checked. */
  problem?: Error;
}

/** The one file that is unlocked, or new. It's kept here rather than in the page, so that
 *  nothing is lost if one has to log in again in between. */
class Edit {
  #at = $state.raw<UnitAddress>();
  #folder = $state.raw<string>();
  #checked = $state.raw<Checked>();
  #timer: ReturnType<typeof setTimeout> | undefined;
  #checking = false;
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

  readonly changed = $derived(this.#at !== undefined && this.text !== this.base.text);
  readonly at = $derived(this.#at);
  /** Where a new file goes. Undefined for one that is there. */
  readonly folder = $derived(this.#folder);
  readonly isNew = $derived(this.#folder !== undefined);
  /** What the review compares with. */
  readonly before = $derived(this.isNew ? "" : this.base.text);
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

  is(unit: UnitAddress): boolean {
    return this.#at !== undefined && unitHref(this.#at) === unitHref(unit);
  }

  begin(unit: UnitAddress, file: FileText) {
    this.#open(unit, file);
  }

  /** Begins a file that doesn't exist yet. `text` is a suggestion. */
  create(unit: UnitAddress, folder: string, text: string) {
    this.#open(unit, { text, hash: "" }, folder);
  }

  #open(unit: UnitAddress, { text, hash }: Pick<FileText, "text" | "hash">, folder?: string) {
    this.close();
    this.#at = unit;
    this.#folder = folder;
    this.base = { text, hash };
    this.text = text;
    void this.#check();
  }

  close() {
    clearTimeout(this.#timer);
    this.#past.clear();
    this.#at = this.#folder = this.#checked = this.failure = this.newer = undefined;
    this.base = { text: "", hash: "" };
    this.text = "";
    this.step = "write";
    this.saving = this.held = false;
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

  /** What the page has just read. */
  seen(now: FileText) {
    if (!this.#at || this.isNew || this.saving || this.#past.has(now.hash)) return;
    if (now.hash === this.base.hash) this.newer = undefined;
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
    this.newer = undefined;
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
      const { text } = this;
      if (this.#folder === undefined) await saveUnit(at.machine, at.file, text, this.base.hash);
      else await createUnit(at.machine, { file: at.file, folder: this.#folder, text });
      return true;
    } catch (e) {
      const problem = e as Error;
      const code = problem instanceof Problem ? problem.code : undefined;
      if (code === "conflict") {
        const { current } = (problem as Problem).details as Conflict;
        // An earlier attempt whose answer got lost.
        if (current?.text === this.text) return true;
        this.#differs(current);
        return false;
      }
      this.failure = problem;
      return code === "notReloaded";
    } finally {
      this.saving = false;
    }
  }

  /** One at a time: each is some work for the machine. */
  async #check() {
    const at = this.#at;
    if (this.#checking || !at || this.checked) return;
    const { text } = this;
    const place = this.#folder === undefined ? "here" : { newIn: this.#folder };
    this.#checking = true;
    let checked: Checked;
    try {
      checked = { text, result: await checkUnit(at.machine, at.file, text, place) };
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
    const stays = this.isNew
      ? to.pathname === NEW
      : unit && this.is(unit) && !to.searchParams.get("tab");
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
