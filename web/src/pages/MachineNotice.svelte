<script lang="ts">
  import type { Machine } from "../api/types.ts";
  import { clock } from "../state/clock.svelte.ts";
  import { ago, HELP } from "../status.ts";
  import ErrorText from "../ui/ErrorText.svelte";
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
    <ErrorText text={message} />
    <p>{HELP[problem]}</p>
  </Notice>
{/if}
