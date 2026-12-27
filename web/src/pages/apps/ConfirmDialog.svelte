<script lang="ts">
  import type { Snippet } from "svelte";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    /** What is removed. */
    title: string;
    act: () => Promise<unknown>;
    close: () => void;
    children: Snippet;
  }
  let { title, act, close, children }: Props = $props();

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

<Dialog title="Remove {title}?" {close} {busy}>
  {@render children()}
  {#if problem}<ProblemNotice title="Can't remove {title}" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button look="danger" onclick={remove} {busy}>{busy ? "Removing…" : "Remove"}</Button>
  {/snippet}
</Dialog>
