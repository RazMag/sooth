<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";

  let { title, problem }: { title: string; problem: Error } = $props();
</script>

<div role="alert">
  <Notice tone="bad" {title}>
    {#if problem instanceof Problem && problem.code === "noAnswer"}
      <!-- Our own words: there was nobody to say it. -->
      <p>{problem.message}</p>
    {:else}
      <ErrorText text={problem.message} />
    {/if}
  </Notice>
</div>
