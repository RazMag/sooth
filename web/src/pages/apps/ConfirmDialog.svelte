<script lang="ts">
  import type { Snippet } from "svelte";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    /** What is removed. */
    title: string;
    act: () => Promise<unknown>;
    /** If it isn't called removing. */
    words?: { title: string; button: string; doing: string };
    /** Of the button. */
    look?: "main" | "danger";
    close: () => void;
    children: Snippet;
  }
  let { title, act, words = { title: "Remove", button: "Remove", doing: "Removing…" }, look = "danger", close, children }: Props = $props();

  let busy = $state(false);
  let problem = $state.raw<Error>();

  async function remove() {
    busy = true;
    problem = undefined;
    try {
      await act();
      close();
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

<Dialog title="{words.title} {title}?" {close} {busy}>
  {@render children()}
  {#if problem}<ProblemNotice title="Can't {words.title.toLowerCase()} {title}" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button {look} onclick={remove} {busy}>{busy ? words.doing : words.button}</Button>
  {/snippet}
</Dialog>
