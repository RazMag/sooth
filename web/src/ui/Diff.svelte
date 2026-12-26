<script lang="ts">
  import { type DiffLine, shorten } from "../diff.ts";

  let { lines }: { lines: DiffLine[] } = $props();

  const LOOKS: Record<DiffLine["kind"], { sign: string; look: string }> = {
    same: { sign: " ", look: "" },
    added: { sign: "+", look: "bg-added text-added-ink" },
    removed: { sign: "−", look: "bg-bad-soft text-bad" },
  };
</script>

<div class="py-2 font-mono text-label leading-6">
  {#each shorten(lines) as line}
    {#if typeof line === "number"}
      <p class="bg-raised px-4 font-sans text-muted">
        {line} unchanged {line === 1 ? "line" : "lines"}
      </p>
    {:else}
      {const { sign, look } = $derived(LOOKS[line.kind])}
      <div class={["flex pr-4", look]}>
        <span class="w-12 shrink-0 pr-3 text-right select-none" aria-hidden="true">
          {line.after ?? line.before}
        </span>
        <!-- Read out too: a colour alone wouldn't be. -->
        <span class="w-5 shrink-0 whitespace-pre select-none">{sign}</span>
        <span class="min-h-6 min-w-0 whitespace-pre-wrap wrap-anywhere">{line.text}{#if line.open}<span class="font-sans">&nbsp; (no line break at the end)</span>{/if}</span>
      </div>
    {/if}
  {/each}
</div>
