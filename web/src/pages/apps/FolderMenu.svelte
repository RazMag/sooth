<script lang="ts">
  import { removeFolder } from "../../api/client.ts";
  import type { Machine } from "../../api/types.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { syncedFolder } from "../../syncs.ts";
  import Menu from "../../ui/Menu.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import RenameFolderDialog from "./RenameFolderDialog.svelte";

  let { machine, folder, old }: { machine: Machine; folder: string; old: boolean } = $props();

  let open = $state<"rename" | "remove">();
  const close = () => (open = undefined);

  /** Its path would be another one meanwhile. */
  const editing = $derived.by(() => {
    if (edit.at?.machine !== machine.id) return false;
    const unit = machine.units.find(({ file }) => file === edit.at?.file);
    // Defaults belong to no quadlet, but can be in a folder too.
    return `${unit?.folder ?? edit.at.file}/`.startsWith(`${folder}/`);
  });
  const synced = $derived(syncedFolder(machine, folder));
  const why = $derived(
    old ? `${machine.id} can't be asked now` : synced ? `${synced} comes from git` : editing ? "Finish or cancel your edit first" : undefined,
  );
  const empty = $derived(machine.folder.empty.includes(folder));
</script>

<Menu
  label="More for the folder {folder}"
  items={() => [
    { label: "Rename", why, act: () => (open = "rename") },
    { label: "Remove", why: why ?? (empty ? undefined : "Only when it's empty"), act: () => (open = "remove") },
  ]}
/>
{#if open === "rename"}
  <RenameFolderDialog {machine} {folder} {close} />
{:else if open === "remove"}
  <ConfirmDialog title="the folder {folder}" act={() => removeFolder(machine.id, folder)} {close}>
    <p>It's empty, so nothing on {machine.id} is lost.</p>
  </ConfirmDialog>
{/if}
