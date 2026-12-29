<script lang="ts">
  import { removeUnit, unitDetails } from "../../api/client.ts";
  import type { Committed, Unit, UnitDetails } from "../../api/types.ts";
  import { router, type UnitAddress } from "../../router.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { nameOf } from "../../status.ts";
  import { STARTS } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import BehindHint from "./BehindHint.svelte";
  import CommitNotice from "./CommitNotice.svelte";
  import { filters } from "./filters.svelte.ts";
  import MessageField from "./MessageField.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";
  import SharedHint from "./SharedHint.svelte";
  import UnitLinks from "./UnitLinks.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** The folder from git that it's in. */
    synced?: string;
    close: () => void;
  }
  let { address, unit, synced, close }: Props = $props();

  let details = $state.raw<UnitDetails>();
  let problem = $state.raw<Error>();
  let busy = $state(false);

  const name = $derived(nameOf(unit.file));
  const path = $derived(unit.folder ? `${unit.folder}/${unit.file}` : unit.file);
  // A volume or an image is there or not, but doesn't run.
  const runs = $derived(
    STARTS.includes(unit.kind) && !!unit.state && !["inactive", "failed"].includes(unit.state.active),
  );
  const own = $derived(details?.own ?? []);
  /** Whether those go too. */
  let all = $state(false);
  const dropIns = $derived(!all && own.some((path) => path.endsWith(".conf")));
  const used = $derived(details ? details.usedBy.length > 0 : false);

  // svelte-ignore state_referenced_locally
  let message = $state(`Delete ${unit.file}`);
  let commit = $state.raw<Committed>();

  // Asked now: what uses it isn't in the event stream.
  async function look() {
    try {
      details = await unitDetails(address.machine, unit.file);
    } catch (e) {
      problem = e as Error;
    }
  }
  void look();

  async function remove() {
    if (!details) return;
    // By the end there may be no unit any more.
    const [{ machine }, { file }] = [address, unit];
    busy = true;
    problem = undefined;
    try {
      commit = await removeUnit(address.machine, unit.file, details.hash, all, synced === undefined ? undefined : message);
      if (commit) await commits.follow(commit)[0];
      // The others go on by themselves: with the unit this dialog is gone too.
      if (commit && commits.first(commit)?.state !== "there") {
        busy = false;
        return;
      }
      close();
      // It takes a while with git, and one can be elsewhere by then.
      if (router.unit?.machine === machine && router.unit.file === file) router.go(filters.list);
    } catch (e) {
      problem = e as Error;
      // It may have changed. Pressing again is then about what is there now.
      await look();
    }
    busy = false;
  }
</script>

<Dialog title={used ? `${name} is still in use` : `Delete ${name}?`} {close} {busy}>
  {#if commit}
    <div role="status"><CommitNotice committed={commit} /></div>
  {:else if used && details}
    <p>These use it and wouldn't start again without it. Change or delete them first.</p>
    <UnitLinks machine={address.machine} files={details.usedBy} onclick={close} />
  {:else}
    {#if synced === undefined}
      <p>
        {runs ? `${name} is stopped first. ` : ""}The file <span class="font-mono text-label wrap-anywhere">{path}</span> is removed from {address.machine}. This
        can't be undone.
      </p>
    {:else}
      <p>
        The file <span class="font-mono text-label wrap-anywhere">{path}</span> is removed from the repository. Then
        {address.machine} stops {name} and removes it.
      </p>
      <SharedHint machine={address.machine} {path} done="deleted" />
    {/if}
    {#if unit.kind === "volume"}
      <p>The data stays: podman keeps the volume itself.</p>
    {:else if unit.kind === "container"}
      <p>Named volumes and folders on the machine stay, with the data in them.</p>
    {/if}
    {#if own.length > 0}
      <label class="flex min-h-11 cursor-pointer items-center gap-3 mid:min-h-0">
        <input type="checkbox" bind:checked={all} class="size-4 shrink-0 accent-accent-fill" />
        Delete what is only about it too:
      </label>
      <ul class="ml-7 font-mono text-label wrap-anywhere">
        {#each own as path}<li>{path}</li>{/each}
      </ul>
      {#if synced !== undefined}<p>What isn't in the repository stays on {address.machine}.</p>{/if}
      {#if dropIns}<p>Drop-ins that stay would apply to a new quadlet of the same name.</p>{/if}
    {/if}
    {#if synced !== undefined}<MessageField bind:value={message} />{/if}
    {#if !unit.state && synced === undefined}
      <p>Sooth can't stop anything that was started from it. Do that first.</p>
    {/if}
  {/if}
  {#if problem}<ProblemNotice title="Can't delete {name}" {problem} />{/if}
  {#if synced !== undefined}<BehindHint machine={address.machine} {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy && !commit}>{used || commit ? "Close" : "Cancel"}</Button>
    {#if !used && !(commit && !busy)}
      <Button look="danger" onclick={remove} {busy} disabled={!details || (synced !== undefined && !message.trim())}>
        {busy ? "Deleting…" : "Delete"}
      </Button>
    {/if}
  {/snippet}
</Dialog>
