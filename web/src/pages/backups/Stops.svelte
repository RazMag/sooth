<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { stoppedFor } from "../../backups.ts";
  import { names } from "../../resources.ts";

  /** Who is down meanwhile. */
  let { machine, volume }: { machine: Machine; volume: string } = $props();
  const stopped = $derived(stoppedFor(machine, [volume]));
</script>

{#if stopped.length > 0}
  <p>
    <strong class="font-medium">{names(stopped, 10)}</strong>
    {stopped.length === 1 ? "is" : "are"} stopped for it and started again afterwards, and so is what depends on {stopped.length === 1 ? "it" : "them"}.
    With a lot of data that can take minutes.
  </p>
{:else}
  <p>Nothing that uses it is running, so nothing has to be stopped.</p>
{/if}
