<script lang="ts">
  import { checkUnit, moveUnit, unitDetails } from "../../api/client.ts";
  import type { Check, Machine, Unit } from "../../api/types.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";
  import FolderField from "./FolderField.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    address: UnitAddress;
    machine: Machine;
    unit: Unit;
    close: () => void;
  }
  let { address, machine, unit, close }: Props = $props();

  // svelte-ignore state_referenced_locally (only where it begins)
  let folder = $state(unit.folder);
  let problem = $state.raw<Error>();
  let busy = $state(false);
  /** What podman says about it, if there is something to say. */
  let doubts = $state.raw<{ folder: string; check: Check }>();

  const name = $derived(nameOf(unit.file));
  const to = $derived(folder.trim().replace(/^\/+|\/+$/g, ""));
  const doubt = $derived(doubts?.folder === to ? doubts.check : undefined);

  async function move(event: SubmitEvent) {
    event.preventDefault();
    if (busy || to === unit.folder) return;
    busy = true;
    problem = undefined;
    try {
      const { text, hash, problems } = await unitDetails(address.machine, unit.file);
      // A file podman can't read has nothing to lose there. Any other is tried first.
      if (!doubt && problems.length === 0) {
        const check = await checkUnit(address.machine, unit.file, text, { movedTo: to });
        if (check.errors.length + check.lost.length + check.changed.length > 0) {
          doubts = { folder: to, check };
          busy = false;
          return;
        }
      }
      await moveUnit(address.machine, unit.file, to, hash);
      close();
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
  const form = $props.id();
</script>

<Dialog title="Move {name}" {close} {busy}>
  <form id={form} onsubmit={move}>
    <FolderField {machine} bind:value={folder} />
  </form>
  <p class="text-label text-muted">What is running goes on running.</p>
  {#if doubt}
    <div role="alert">
      <Notice tone="warn" title="It wouldn't be the same there">
        {#if doubt.changed.length > 0}
          <p>The file has paths that are relative to its folder. They would lead somewhere else.</p>
        {/if}
        <Complaints all={doubt.errors} />
      </Notice>
    </div>
  {/if}
  {#if problem}<ProblemNotice title="Can't move {name}" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button type="submit" {form} look="main" {busy} disabled={to === unit.folder}>
      {busy ? "Moving…" : doubt ? "Move anyway" : "Move"}
    </Button>
  {/snippet}
</Dialog>
