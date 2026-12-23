<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    tone: "bad" | "warn";
    children?: Snippet;
  }
  let { title, tone, children }: Props = $props();
</script>

<div
  class={[
    "rounded-box border px-4 py-3",
    tone === "bad" ? "border-bad bg-bad-soft" : "border-warn bg-warn-soft",
  ]}
>
  <p class={["font-bold", tone === "bad" ? "text-bad" : "text-warn"]}>{title}</p>
  {@render children?.()}
</div>
