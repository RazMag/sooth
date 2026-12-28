<script lang="ts">
  import { removeSync } from "../../api/client.ts";
  import type { GitSync, Machine } from "../../api/types.ts";
  import { plural } from "../../status.ts";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";

  interface Props {
    machine: Machine;
    sync: GitSync;
    removed: () => Promise<void>;
    close: () => void;
  }
  let { machine, sync, removed, close }: Props = $props();

  // They go one after the other, but it's about all that were there.
  // svelte-ignore state_referenced_locally
  const inside = machine.units.filter(({ folder }) => `${folder}/`.startsWith(`${sync.folder}/`)).length;
  /** Whether they go too. */
  let all = $state(false);
</script>

<ConfirmDialog
  title="the git sync of {sync.folder}"
  act={async () => {
    await removeSync(machine.id, sync.file, all);
    await removed();
  }}
  {close}
>
  <p>{machine.id} doesn't get new commits any more. The repository isn't touched.</p>
  {#if inside > 0}
    <label class="flex min-h-11 cursor-pointer items-center gap-3 mid:min-h-7">
      <input type="checkbox" bind:checked={all} class="size-4 shrink-0 accent-accent-fill" />
      Stop its {plural(inside, "quadlet")} and take the folder {sync.folder} away
    </label>
    {#if !all}<p>Otherwise they go on, and you can change them here.</p>{/if}
  {/if}
  <p class="text-label text-muted">
    What it has downloaded stays on {machine.id} in <span class="font-mono wrap-anywhere">~/.local/state/sooth-sync/{sync.folder}</span>,
    because containers may keep data in there.{sync.secret ? ` The secret ${sync.secret} stays too.` : ""}
  </p>
</ConfirmDialog>
