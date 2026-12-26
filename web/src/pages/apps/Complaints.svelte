<script lang="ts">
  import type { Complaint } from "../../api/types.ts";
  import ErrorText from "../../ui/ErrorText.svelte";

  let { all }: { all: Complaint[] } = $props();
</script>

<ul class="flex flex-col gap-1">
  {#each all as { line, message }}
    <li>
      {#if line !== null}<span class="font-medium">Line {line}</span>{/if}
      <ErrorText text={message} />
    </li>
  {/each}
</ul>
