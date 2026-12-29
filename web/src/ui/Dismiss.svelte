<script lang="ts">
  import X from "@lucide/svelte/icons/x";

  let { act }: { act: () => void } = $props();
</script>

<!-- For what has worked and only has to be seen. -->
<button
  type="button"
  onclick={act}
  title="Dismiss"
  aria-label="Dismiss"
  class="-mr-2 flex size-11 shrink-0 items-center justify-center rounded-box text-muted hover:text-ink mid:size-9.5"
>
  <X size={18} aria-hidden="true" />
</button>
