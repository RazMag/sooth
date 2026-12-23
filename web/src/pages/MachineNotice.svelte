<script lang="ts">
  import type { Machine } from "../api/types.ts";
  import { clock } from "../state/clock.svelte.ts";
  import { ago, HELP } from "../status.ts";
  import Notice from "../ui/Notice.svelte";

  let { machine }: { machine: Machine } = $props();
</script>

{#if machine.link.state === "offline"}
  {const { since, message, problem } = $derived(machine.link)}
  <Notice
    tone="warn"
    title={machine.facts
      ? `${machine.id} is offline. Last seen ${ago(since, clock.now)}`
      : `Can't connect to ${machine.id}`}
  >
    <p class="wrap-anywhere">{message.charAt(0).toUpperCase() + message.slice(1)}. {HELP[problem]}</p>
  </Notice>
{/if}
