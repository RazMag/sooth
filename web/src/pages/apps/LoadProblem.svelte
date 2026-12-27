<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";

  let { title, problem, again }: { title: string; problem: Error; again: () => void } = $props();
</script>

<Notice tone="bad" {title}>
  {#if problem instanceof Problem && problem.code === "noAnswer"}
    <!-- Our own words: there was nobody to say it. -->
    <p>{problem.message}</p>
  {:else}
    <ErrorText text={problem.message} />
  {/if}
  <div class="mt-2"><Button onclick={again}>Try again</Button></div>
</Notice>
