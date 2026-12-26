<script lang="ts">
  import Play from "@lucide/svelte/icons/play";
  import RotateCw from "@lucide/svelte/icons/rotate-cw";
  import type { Unit } from "../../api/types.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { allowed, DOING, nameOf } from "../../status.ts";

  let { address, unit }: { address: UnitAddress; unit: Unit } = $props();

  const running = $derived(actions.running(address));
  const can = $derived(allowed(unit.state));
  const main = $derived(running ?? can.find((action) => action !== "stop"));
  const label = $derived(
    running
      ? `${DOING[running]} ${nameOf(unit.file)}`
      : `${main === "start" ? "Start" : "Restart"} ${nameOf(unit.file)}`,
  );
</script>

{#if main}
  <!-- Above the link that covers the row. -->
  <button
    type="button"
    onclick={() => !running && actions.run(address, main)}
    aria-disabled={running ? true : undefined}
    aria-label={label}
    title={label}
    class="relative flex size-9 items-center justify-center rounded-box text-muted hover:bg-ground hover:text-ink aria-disabled:opacity-60"
  >
    {#if main === "start" && !running}
      <Play size={16} aria-hidden="true" />
    {:else}
      <RotateCw size={16} aria-hidden="true" class={running && "motion-safe:animate-spin"} />
    {/if}
  </button>
{/if}
