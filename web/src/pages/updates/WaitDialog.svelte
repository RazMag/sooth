<script lang="ts">
  import type { Machine, Unit } from "../../api/types.ts";
  import { nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { review } from "./review.ts";

  let { machine, unit, close }: { machine: Machine; unit: Unit; close: () => void } = $props();

  let busy = $state(false);
  let problem = $state.raw<Error>();
  async function submit() {
    [busy, problem] = [true, undefined];
    try {
      await review({ machine: machine.id, file: unit.file }, { tag: null, auto: null, wait: true });
      close();
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

<Dialog title="Wait for the health check of {nameOf(unit.file)}" {close} {busy}>
  <p>With <span class="font-mono">Notify=healthy</span> it counts as started only once its health check works. If an update doesn't get that far, podman goes back to the old image.</p>
  <p>
    That takes as long as a start may take, which is 90 seconds unless <span class="font-mono">TimeoutStartSec=</span> under
    <span class="font-mono">[Service]</span> says something else. Choose a time that suits the app: it's down until then, but one that
    needs longer to start wouldn't start any more.
  </p>
  {#if problem}<ProblemNotice title="Can't change that" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button look="main" onclick={submit} {busy}>{busy ? "Looking…" : "Review change"}</Button>
  {/snippet}
</Dialog>
