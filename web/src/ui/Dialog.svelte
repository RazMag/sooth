<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    close: () => void;
    /** Something is going on that can't be called off. */
    busy?: boolean;
    children: Snippet;
    buttons: Snippet;
  }
  let { title, close, busy = false, children, buttons }: Props = $props();
  const id = $props.id();

  let dialog: HTMLDialogElement;
  $effect(() => dialog.showModal());

  // What is below shouldn't hear of it: Esc closes one thing at a time.
  function key(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    event.preventDefault();
    if (!busy) close();
  }
</script>

<!-- Phones can ask for it to close without a key. -->
<dialog
  bind:this={dialog}
  aria-labelledby={id}
  onkeydown={key}
  oncancel={(event) => {
    event.preventDefault();
    if (!busy) close();
  }}
  class="m-auto w-[calc(100%-2rem)] max-w-130 rounded-dialog border border-line-strong bg-surface p-5 text-ink shadow-dialog backdrop:bg-scrim/50"
>
  <h2 {id} class="text-dialog tracking-[-0.01em] wrap-anywhere">{title}</h2>
  <div class="mt-3 flex flex-col gap-3">{@render children()}</div>
  <div class="mt-5 flex flex-wrap justify-end gap-2">{@render buttons()}</div>
</dialog>
