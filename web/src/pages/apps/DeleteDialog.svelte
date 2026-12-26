<script lang="ts">
  import { removeUnit, unitDetails } from "../../api/client.ts";
  import type { Machine, Unit, UnitDetails } from "../../api/types.ts";
  import { router, type UnitAddress } from "../../router.svelte.ts";
  import { nameOf } from "../../status.ts";
  import { STARTS } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import { filters } from "./filters.svelte.ts";
  import ProblemNotice from "./ProblemNotice.svelte";
  import UnitLinks from "./UnitLinks.svelte";

  interface Props {
    address: UnitAddress;
    machine: Machine;
    unit: Unit;
    close: () => void;
  }
  let { address, machine, unit, close }: Props = $props();

  let details = $state.raw<UnitDetails>();
  let problem = $state.raw<Error>();
  let busy = $state(false);

  const name = $derived(nameOf(unit.file));
  const path = $derived(unit.folder ? `${unit.folder}/${unit.file}` : unit.file);
  // A volume or an image is there or not, but doesn't run.
  const runs = $derived(
    STARTS.includes(unit.kind) && !!unit.state && !["inactive", "failed"].includes(unit.state.active),
  );
  const dropIns = $derived(machine.folder.dropIns.some((f) => `/${f}`.includes(`/${unit.file}.d/`)));
  const used = $derived(details ? details.usedBy.length > 0 : false);

  // Asked now: what uses it isn't in the event stream.
  async function look() {
    try {
      details = await unitDetails(address.machine, unit.file);
    } catch (e) {
      problem = e as Error;
    }
  }
  void look();

  async function remove() {
    if (!details) return;
    busy = true;
    problem = undefined;
    try {
      await removeUnit(address.machine, unit.file, details.hash);
      close();
      router.go(filters.list);
    } catch (e) {
      problem = e as Error;
      // It may have changed. Pressing again is then about what is there now.
      await look();
    }
    busy = false;
  }
</script>

<Dialog title={used ? `${name} is still in use` : `Delete ${name}?`} {close} {busy}>
  {#if used && details}
    <p>These use it and wouldn't start again without it. Change or delete them first.</p>
    <UnitLinks machine={address.machine} files={details.usedBy} onclick={close} />
  {:else}
    <p>
      {runs ? `${name} is stopped first. ` : ""}The file <span class="font-mono text-label wrap-anywhere">{path}</span> is removed from {address.machine}. This
      can't be undone.
    </p>
    {#if unit.kind === "volume"}
      <p>The data stays: podman keeps the volume itself.</p>
    {:else if unit.kind === "container"}
      <p>Named volumes and folders on the machine stay, with the data in them.</p>
    {/if}
    {#if dropIns}
      <p>Its drop-ins stay too. They would apply to a new quadlet of the same name.</p>
    {/if}
    {#if !unit.state}
      <p>Sooth can't stop anything that was started from it. Do that first.</p>
    {/if}
  {/if}
  {#if problem}<ProblemNotice title="Can't delete {name}" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>{used ? "Close" : "Cancel"}</Button>
    {#if !used}
      <Button look="danger" onclick={remove} {busy} disabled={!details}>{busy ? "Deleting…" : "Delete"}</Button>
    {/if}
  {/snippet}
</Dialog>
