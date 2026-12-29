<script lang="ts">
  import type { Snippet } from "svelte";

  let { title, text, children }: { title: string; text?: string; children: Snippet } = $props();
</script>

<section class="mt-5 rounded-box border border-line-strong bg-surface p-5">
  <h2>{title}</h2>
  {#if text}<p class="mt-1 max-w-150 text-muted">{text}</p>{/if}
  <div class="mt-4">{@render children()}</div>
</section>
