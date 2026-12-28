<script lang="ts">
  import { untrack } from "svelte";
  import type { GitSync, Machine } from "../../api/types.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { syncRuns, Syncs } from "../../state/syncs.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import RemoveSync from "./RemoveSync.svelte";
  import SyncCard from "./SyncCard.svelte";
  import SyncForm from "./SyncForm.svelte";
  import { newsOf } from "./syncs.ts";

  let { machine, old }: { machine: Machine; old: boolean } = $props();

  const syncs = new Syncs();
  const id = $derived(machine.id);
  const known = $derived(syncs.all[id]);
  let adding = $state(false);
  /** Changing one shows its form in the place of its card. */
  let changing = $state<string>();
  /** Its card is gone before all of it is over, so the dialog isn't in there. */
  let removing = $state.raw<GitSync>();

  // What each run came to is only on the machine, and the times on the page move on.
  const news = $derived(newsOf(machine));
  $effect(() => {
    void [news, clock.now];
    if (old || document.hidden) return;
    untrack(() => void syncs.load(id));
  });
  const reload = async () => void (await syncs.load(id));

  async function run(file: string) {
    await syncRuns.start(id, file);
    await reload();
  }

  async function added(folder: string) {
    adding = false;
    const sync = (await syncs.load(id)).find((sync) => sync.folder === folder);
    if (sync) void run(sync.file);
  }
</script>

<div class="flex flex-col gap-6">
  <div class="max-w-150">
    <p>Folders of quadlets that {machine.id} gets from git. When there is a new commit, it starts and restarts what has changed.</p>
    <p class="mt-1 text-label text-muted">
      It does so by itself, even when sooth isn't running. A commit that podman can't use changes nothing, and is shown here.
    </p>
    {#if machine.facts && !machine.facts.linger}
      <p class="mt-1 text-label text-muted">
        Only while the user {machine.facts.user} is logged in there: "Runs without a login" is off, under Overview.
      </p>
    {/if}
  </div>

  {#if known?.failed && !old}
    <LoadProblem title="Can't show the git syncs" problem={known.failed} again={reload} />
  {/if}
  {#if !known?.syncs}
    {#if old || !known?.failed}
      <p class="max-w-150 text-muted">
        {old ? `Sooth can't reach ${machine.id}, so it can't show its git syncs. They go on without sooth as long as ${machine.id} is running.` : "Loading…"}
      </p>
    {/if}
  {:else}
    {#each known.syncs as sync (sync.file)}
      {#if changing === sync.file}
        <SyncForm
          {machine}
          {old}
          {sync}
          close={() => (changing = undefined)}
          saved={async () => {
            changing = undefined;
            await reload();
          }}
        />
      {:else}
        <SyncCard {machine} {old} {sync} run={() => run(sync.file)} {reload} change={() => (changing = sync.file)} remove={() => (removing = sync)} />
      {/if}
    {:else}
      {#if !adding}<p class="text-muted">There are none so far.</p>{/if}
    {/each}
    {#if adding}
      <SyncForm {machine} {old} close={() => (adding = false)} saved={added} />
    {:else}
      <div><Button disabled={old} onclick={() => (adding = true)}>Add a folder from git</Button></div>
    {/if}
  {/if}
</div>

{#if removing}
  <RemoveSync {machine} sync={removing} removed={reload} close={() => (removing = undefined)} />
{/if}
