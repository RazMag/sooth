<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";

  interface Props extends HTMLButtonAttributes {
    look?: "main" | "normal";
    /** Shows that it's working, and can't be pressed again. */
    busy?: boolean;
  }
  let { look = "normal", busy = false, onclick, children, ...rest }: Props = $props();
</script>

<!-- While busy it isn't `disabled`: the keyboard would lose its place. -->
<button
  type="button"
  {...rest}
  onclick={(event) => (busy ? event.preventDefault() : onclick?.(event))}
  aria-busy={busy}
  aria-disabled={busy || undefined}
  class={[
    "h-11 rounded-box border px-4 font-medium disabled:opacity-60 aria-disabled:opacity-60 mid:h-9.5",
    look === "main"
      ? "border-accent-fill bg-accent-fill text-on-accent"
      : "border-line-strong bg-surface hover:bg-raised",
  ]}
>
  {@render children?.()}
</button>
