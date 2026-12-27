<script lang="ts">
  import { onDestroy } from "svelte";
  import type { Unit } from "../../api/types.ts";
  import { names, type ResourceKind } from "../../resources.ts";
  import { actions, type Batch, progress } from "../../state/actions.svelte.ts";
  import { allowed } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";

  interface Props {
    machine: string;
    /** What uses that which has changed. */
    users: Unit[];
    kind: ResourceKind;
    old: boolean;
  }
  let { machine, users, kind, old }: Props = $props();

  // Those that have failed too: this may be what they were waiting for.
  const restartable = $derived(users.filter(({ state }) => allowed(state).includes("restart")));
  let batch = $state.raw<Batch>();

  function restart() {
    void actions.runAll(restartable.map(({ file }) => ({ machine, file })), "restart");
    batch = actions.batch;
  }
  // It isn't about what is selected in Apps.
  onDestroy(() => {
    if (batch && actions.batch === batch) actions.batch = undefined;
  });
</script>

<!-- For a change that has worked. -->
<div class="rounded-box bg-accent-soft px-4 py-3">
  <p role="status">
    {#if kind === "registries"}
      Signed in.
    {:else}
      Saved.
      {#if batch}
        <span class={batch.failed ? "text-bad" : ""}>{progress(batch)}{batch.over ? "." : ""}</span>
      {:else if restartable.length > 0}
        {names(restartable)} {restartable.length === 1 ? "gets" : "get"} the new value only with a restart.
      {/if}
    {/if}
  </p>
  {#if batch?.problem}<ErrorText text={batch.problem.message} />{/if}
  {#if kind !== "registries" && restartable.length > 0 && !(batch?.over && !batch.failed)}
    <div class="mt-2">
      <Button onclick={restart} disabled={old} busy={batch !== undefined && !batch.over}>
        {batch && !batch.over ? "Restarting…" : restartable.length === 1 ? `Restart ${names(restartable)}` : `Restart ${restartable.length}`}
      </Button>
    </div>
  {/if}
</div>
