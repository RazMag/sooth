<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    label: string;
    hint?: string;
    /** Gets what connects the box with its label and hint, and how it looks. */
    children: Snippet<[{ id: string; "aria-describedby": string | undefined; class: string }]>;
  }
  let { label, hint, children }: Props = $props();
  const id = $props.id();
</script>

<div>
  <label for={id} class="text-label font-medium">{label}</label>
  {@render children({
    id,
    "aria-describedby": hint ? `${id}-hint` : undefined,
    class:
      "mt-1 block h-11 w-full rounded-box border border-line-field bg-surface px-3 mid:h-9.5",
  })}
  {#if hint}<p id="{id}-hint" class="mt-1 text-label text-muted wrap-anywhere">{hint}</p>{/if}
</div>
