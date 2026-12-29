<script lang="ts">
  import { checkUnit, moveUnit, unitDetails } from "../../api/client.ts";
  import type { Check, Committed } from "../../api/types.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import { syncedFolder } from "../../syncs.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Notice from "../../ui/Notice.svelte";
  import BehindHint from "./BehindHint.svelte";
  import CommitNotice from "./CommitNotice.svelte";
  import Complaints from "./Complaints.svelte";
  import FolderField from "./FolderField.svelte";
  import type { Listed } from "./groups.ts";
  import MessageField from "./MessageField.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";
  import SharedHint from "./SharedHint.svelte";

  let { what, close }: { what: Listed[]; close: () => void } = $props();

  // Only what was there when it was opened counts. If a file has changed since,
  // the server says so.
  // svelte-ignore state_referenced_locally
  let left = $state.raw(what);
  // svelte-ignore state_referenced_locally
  const [first] = what;
  // svelte-ignore state_referenced_locally
  let folder = $state(what.every(({ unit }) => unit.folder === first?.unit.folder) ? (first?.unit.folder ?? "") : "");
  let problems = $state.raw<{ name: string; problem: Error }[]>([]);
  /** How many are done with, while it's going on. */
  let done = $state<number>();
  /** What podman says about it, if there is something to say. */
  let doubts = $state.raw<{ folder: string; found: { name: string; check: Check }[] }>();

  const many = $derived(what.length > 1);
  const title = $derived(many ? plural(what.length, "quadlet") : nameOf(first?.unit.file ?? ""));
  const to = $derived(folder.trim().replace(/^\/+|\/+$/g, ""));
  /** The folder from git that it's in. It can't leave that, and several can't be moved there at once. */
  const synced = $derived(what.length === 1 && first ? syncedFolder(first.machine, first.unit.folder) : undefined);
  const folders = $derived(
    [...new Set(what.flatMap(({ machine }) => machine.folder.folders.filter((folder) => syncedFolder(machine, folder) === synced)))].sort(),
  );
  const outside = $derived(synced !== undefined && !`${to}/`.startsWith(`${synced}/`));
  /** Null until someone types another one. */
  let typed = $state<string | null>(null);
  const message = $derived(typed ?? `Move ${first?.unit.file} to ${to}`);
  let commit = $state.raw<Committed>();
  const affected = $derived(left.filter(({ unit }) => unit.folder !== to));
  const found = $derived(doubts?.folder === to ? doubts.found : undefined);
  const elsewhere = $derived(found?.filter(({ check }) => check.changed.length > 0) ?? []);
  const busy = $derived(done !== undefined);

  async function move(event: SubmitEvent) {
    event.preventDefault();
    if (busy || outside || affected.length === 0) return;
    const [target, units, sure] = [to, affected, found !== undefined];
    problems = [];
    done = 0;
    // All are tried before any is moved.
    const [ready, doubtful]: [{ one: Listed; hash: string }[], { name: string; check: Check }[]] = [[], []];
    for (const one of units) {
      const { file } = one.unit;
      try {
        const { text, hash, problems } = await unitDetails(one.machine.id, file);
        ready.push({ one, hash });
        // A file podman can't read has nothing to lose there.
        if (!sure && problems.length === 0) {
          const check = await checkUnit(one.machine.id, file, text, { movedTo: target });
          if (check.errors.length + check.lost.length + check.changed.length > 0) {
            doubtful.push({ name: nameOf(file), check });
          }
        }
      } catch (e) {
        problems = [...problems, { name: nameOf(file), problem: e as Error }];
      }
    }
    if (doubtful.length > 0) {
      doubts = { folder: target, found: doubtful };
      done = undefined;
      return;
    }
    // One after the other: each has systemd read everything anew.
    for (const { one, hash } of ready) {
      try {
        commit = await moveUnit(one.machine.id, one.unit.file, target, hash, synced === undefined ? undefined : message);
        // Until then it's still in the old one.
        if (commit) await Promise.all(commits.follow(commit));
        if (commit && !commits.arrived(commit)) {
          done = undefined;
          return;
        }
        left = left.filter((other) => other !== one);
      } catch (e) {
        problems = [...problems, { name: nameOf(one.unit.file), problem: e as Error }];
      }
      done = (done ?? 0) + 1;
    }
    done = undefined;
    if (problems.length === 0) close();
  }
  const form = $props.id();
</script>

<Dialog title="Move {title}" {close} {busy}>
  <form id={form} onsubmit={move}>
    <FolderField {folders} bind:value={folder} />
  </form>
  {#if outside}<p>{synced} comes from git, so it can only be moved within {synced}.</p>{/if}
  <p class="text-label text-muted">What is running goes on running. Drop-ins and env files that only {many ? "one of them has" : "it has"} move along.</p>
  {#if found}
    <div role="alert">
      <Notice tone="warn" title="It wouldn't be the same there">
        {#if elsewhere.length > 0}
          <p>
            {many ? `These have` : "The file has"} paths that are relative to {many ? "their" : "its"} folder. They would
            lead somewhere else{many ? `: ${elsewhere.map(({ name }) => name).join(", ")}.` : "."}
          </p>
        {/if}
        <Complaints all={found.flatMap(({ check }) => check.errors)} />
      </Notice>
    </div>
  {/if}
  {#if synced !== undefined && !commit && first}
    <SharedHint machine={first.machine.id} path={`${first.unit.folder}/${first.unit.file}`} done="moved" />
    <MessageField bind:value={() => message, (to) => (typed = to)} />
  {/if}
  <div role="status" class="empty:hidden">
    {#if commit}<CommitNotice committed={commit} />{/if}
  </div>
  {#each problems as { name, problem } (name)}
    <ProblemNotice title="Can't move {name}" {problem} />
    {#if synced !== undefined && first}<BehindHint machine={first.machine.id} {problem} />{/if}
  {/each}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy && !commit}>{commit || (left.length < what.length && !busy) ? "Close" : "Cancel"}</Button>
    {#if !commit || busy}
    <Button type="submit" {form} look="main" {busy} disabled={!busy && (affected.length === 0 || outside || (synced !== undefined && !message.trim()))}>
      {#if done !== undefined}
        {many ? `Moving… ${done} of ${affected.length + done}` : "Moving…"}
      {:else}
        {synced !== undefined ? "Commit" : "Move"}{found ? " anyway" : ""}
      {/if}
    </Button>
    {/if}
  {/snippet}
</Dialog>
