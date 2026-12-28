<script lang="ts">
  import type { Unit } from "../../api/types.ts";
  import { allowed, nameOf } from "../../status.ts";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import CommitNotice from "./CommitNotice.svelte";
  import type { Saved } from "./saving.ts";

  let { saved, unit, machine }: { saved: Saved | undefined; unit: Unit; machine: string } = $props();
  const running = $derived(allowed(unit.state).includes("restart") && unit.state?.active !== "failed");
</script>

<!-- Always there, or a screen reader wouldn't notice the text appearing. -->
<div role="status" class="empty:hidden">
  {#if saved?.problem}
    <Notice tone="bad" title="Saved, but systemd still uses the old version">
      <ErrorText text={saved.problem.message} />
    </Notice>
  {:else if saved?.commit}
    <CommitNotice {machine} commit={saved.commit} />
  {:else if saved}
    <p class="rounded-box bg-accent-soft px-4 py-2">
      Saved.{#if running && !saved.restart && !saved.harmless}{" "}{nameOf(unit.file)} uses the old version until you restart it.{/if}
    </p>
  {/if}
</div>
