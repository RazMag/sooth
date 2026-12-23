<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";

  interface Props extends HTMLButtonAttributes {
    look?: "main" | "normal";
    /** Shows that it's working, and can't be pressed again. */
    busy?: boolean;
  }
  let { look = "normal", busy = false, disabled, children, ...rest }: Props = $props();
</script>

<button
  type="button"
  {...rest}
  disabled={disabled || busy}
  aria-busy={busy}
  class={[
    "h-11 rounded-box border px-4 font-medium disabled:opacity-60 mid:h-9.5",
    look === "main"
      ? "border-accent-fill bg-accent-fill text-on-accent"
      : "border-line-strong bg-surface hover:bg-raised",
  ]}
>
  {@render children?.()}
</button>
