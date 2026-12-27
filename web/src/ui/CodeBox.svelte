<script lang="ts">
  import type { Snippet } from "svelte";
  import Lock from "@lucide/svelte/icons/lock";
  import type { Part, PartKind } from "../highlight.ts";
  import Path from "./Path.svelte";

  interface Props {
    /** The file it is from. */
    name: string;
    lines: Part[][];
    /** Lines with something wrong, counted from 1. */
    wrong?: number[];
    /** The button that unlocks it. */
    action?: Snippet;
  }
  let { name, lines, wrong = [], action }: Props = $props();

  const LOOKS: Record<PartKind, string> = {
    section: "font-bold text-accent",
    key: "font-medium",
    comment: "text-muted",
    text: "",
  };
</script>

<div class="overflow-hidden rounded-box border border-line-strong bg-surface">
  <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-line-strong bg-raised px-4 py-2 text-label">
    <Path path={name} />
    <div class="flex items-center gap-4">
      <span class="flex items-center gap-1.5 text-muted">
        <Lock size={14} aria-hidden="true" /> Read-only
      </span>
      {#if action}<div class="text-body">{@render action()}</div>{/if}
    </div>
  </div>
  <div class="py-2 font-mono text-label leading-6">
    {#each lines as parts, i}
      <div class={["flex pr-4", wrong.includes(i + 1) && "bg-bad-soft"]}>
        <span class="w-12 shrink-0 pr-4 text-right text-muted select-none" aria-hidden="true">{i + 1}</span>
        <!-- A blank line still needs its height. -->
        <span class="min-h-6 min-w-0 whitespace-pre-wrap wrap-anywhere">{#each parts as { kind, text, href }}{#if href}<a {href} class="text-accent underline underline-offset-2 hover:decoration-2">{text}</a>{:else}<span class={LOOKS[kind]}>{text}</span>{/if}{/each}</span>
      </div>
    {/each}
  </div>
</div>
