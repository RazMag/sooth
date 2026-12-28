<script lang="ts">
  import type { Machine, Unit } from "../../api/types.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import DeleteDialog from "./DeleteDialog.svelte";
  import MoveDialog from "./MoveDialog.svelte";

  interface Props {
    address: UnitAddress;
    machine: Machine;
    unit: Unit;
    /** Why the machine can't be asked, if it can't. */
    away?: string;
    /** The folder from git that it's in. */
    synced?: string;
  }
  let { address, machine, unit, away, synced }: Props = $props();

  let open = $state<"move" | "delete">();
  const editing = $derived(edit.isOf(address));
  const why = $derived(away ?? (synced !== undefined ? `The folder ${synced} comes from git, so change it there.` : editing ? "Finish or cancel your edit first." : undefined));
  const close = () => (open = undefined);
</script>

<div class="flex gap-2">
  <Button onclick={() => (open = "move")} disabled={!!why} title={why}>Move</Button>
  <Button onclick={() => (open = "delete")} disabled={!!why} title={why}>Delete</Button>
</div>
{#if open === "move"}
  <MoveDialog what={[{ machine, unit }]} {close} />
{:else if open === "delete"}
  <DeleteDialog {address} {unit} {close} />
{/if}
