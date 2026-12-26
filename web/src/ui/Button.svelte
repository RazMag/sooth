<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";

  interface Props extends HTMLButtonAttributes {
    /** `danger` is for what can't be undone. */
    look?: "main" | "normal" | "danger";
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
    {
      main: "border-accent-fill bg-accent-fill text-on-accent",
      normal: "border-line-strong bg-surface hover:bg-raised",
      danger: "border-bad bg-surface text-bad hover:bg-bad-soft",
    }[look],
  ]}
>
  {@render children?.()}
</button>
