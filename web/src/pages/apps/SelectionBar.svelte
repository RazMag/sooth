<script lang="ts">
  import type { Action } from "../../api/types.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed, DOING, DONE } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import type { Listed } from "./groups.ts";
  import MoveDialog from "./MoveDialog.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";
  import { selection } from "./rows.svelte.ts";

  let { chosen }: { chosen: Listed[] } = $props();

  // Those it began with: a moved one may not match the filter any more.
  let moving = $state.raw<Listed[]>();

  const at = ({ machine, unit }: Listed) => ({ machine: machine.id, file: unit.file });
  const ACTIONS: { action: Action; label: string }[] = [
    { action: "start", label: "Start" },
    { action: "stop", label: "Stop" },
    { action: "restart", label: "Restart" },
  ];
  const can = (action: Action) =>
    chosen.filter((one) => allowed(one.unit.state).includes(action) && !actions.running(at(one)));

  const batch = $derived(actions.batch);
  const said = $derived.by(() => {
    if (!batch) return "";
    if (!batch.over) return `${DOING[batch.action]} ${batch.worked + batch.failed} of ${batch.total} done`;
    const parts = [
      batch.worked > 0 && `${DONE[batch.action]} ${batch.worked}`,
      batch.failed > 0 && `${batch.failed} failed`,
    ];
    return parts.filter(Boolean).join(", ");
  });
  const editing = $derived(chosen.some((one) => edit.is(at(one))));

  function clear() {
    selection.clear();
    actions.batch = undefined;
  }
</script>

{#if chosen.length > 0 || moving}
  <!-- On a phone the sections are below it. -->
  <div
    role="group"
    aria-label="Selected"
    class="sticky bottom-20 z-2 rounded-box border border-line-strong bg-surface p-3 shadow-menu mid:bottom-0"
  >
    <div class="flex flex-wrap items-center gap-2">
      <div class="mr-auto pl-1">
        <span class="font-bold">{chosen.length} selected</span>
        <span role="status" class={["ml-2", batch?.failed ? "text-bad" : "text-muted"]}>{said}</span>
      </div>
      {#each ACTIONS as { action, label } (action)}
        {const units = $derived(can(action).map(at))}
        <!-- Not all of them may be in the right state. -->
        <Button disabled={units.length === 0} onclick={() => actions.runAll(units, action)}>
          {label}{units.length > 0 ? ` ${units.length}` : ""}
        </Button>
      {/each}
      <Button
        disabled={editing}
        title={editing ? "Finish or cancel your edit first." : undefined}
        onclick={() => (moving = chosen)}
      >
        Move
      </Button>
      <Button onclick={clear}>Clear</Button>
    </div>
    {#if batch?.problem}
      <div class="mt-3">
        <ProblemNotice title="Not all of them could be asked" problem={batch.problem} />
      </div>
    {/if}
  </div>
{/if}
{#if moving}
  <MoveDialog what={moving} close={() => (moving = undefined)} />
{/if}
