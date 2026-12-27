<script lang="ts">
  import { removeBackup } from "../../api/client.ts";
  import type { Backup, Machine } from "../../api/types.ts";
  import { taken } from "../../backups.ts";
  import { resourceHref } from "../../router.svelte.ts";
  import { jobs } from "../../state/backups.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { ago } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Menu from "../../ui/Menu.svelte";
  import { bytes } from "../../usage.ts";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import Stops from "./Stops.svelte";

  interface Props {
    machine: Machine;
    files: Backup[];
    /** Whether they are about more than one volume. */
    several?: boolean;
    old: boolean;
    /** Something on that machine is being backed up or restored. */
    busy: boolean;
    /** One is gone. */
    changed: () => void;
  }
  let { machine, files, several = false, old, busy, changed }: Props = $props();

  let asked = $state.raw<{ what: "restore" | "remove"; backup: Backup }>();
  let first = $state(true);
  /** After a week `ago` is a date by itself. */
  const recent = ({ at }: Backup) => clock.now - at < 7 * 86_400_000;
  const isThere = (volume: string) => !!machine.supplies?.volumes.some(({ name }) => name === volume);

  async function restore(backup: Backup) {
    jobs.restore(machine.id, backup, first);
  }
  async function remove({ file }: Backup) {
    await removeBackup(machine.id, file);
    changed();
  }
</script>

<ul class="rounded-box border border-line-strong bg-surface">
  {#each files as backup (backup.file)}
    {const there = $derived(isThere(backup.volume))}
    <li class={["flex items-center justify-between gap-4 border-b border-line py-2 pr-2 pl-4 last:border-0", old && "text-muted"]}>
      <div class="min-w-0">
        {#if several}
          {#if there}
            <a href={resourceHref({ kind: "volumes", machine: machine.id, name: backup.volume })} class="font-medium text-accent wrap-anywhere hover:underline">{backup.volume}</a>
          {:else}
            <span class="font-medium wrap-anywhere">{backup.volume}</span>
          {/if}
        {/if}
        {#if !several}<p class="font-medium" title={backup.file}>{taken(backup.at)}</p>{/if}
        <p class="text-label text-muted" title={backup.file}>
          {[several && taken(backup.at), recent(backup) && ago(backup.at, clock.now), bytes(backup.size), !there && "there is no such volume now"].filter(Boolean).join(" · ")}
        </p>
      </div>
      <div class="flex shrink-0 items-center gap-1">
        {#if !several}
          <Button disabled={old || busy || !there} onclick={() => ([first, asked] = [true, { what: "restore", backup }])}>
            Restore<span class="sr-only"> the one from {taken(backup.at)}</span>
          </Button>
        {/if}
        <Menu
          label="More for the backup of {backup.volume} from {taken(backup.at)}"
          items={() => [{ label: "Remove", act: () => (asked = { what: "remove", backup }), why: old ? `${machine.id} is offline` : undefined }]}
        />
      </div>
    </li>
  {/each}
</ul>

{#if asked}
  {const { what, backup } = $derived(asked)}
  {#if what === "restore"}
    <ConfirmDialog
      title={backup.volume}
      act={() => restore(backup)}
      close={() => (asked = undefined)}
      look={first ? "main" : "danger"}
      words={{ title: "Restore", button: "Restore", doing: "Restoring…" }}
    >
      <p>What is in the volume now is removed, and replaced with what was in it on {taken(backup.at)}.</p>
      <Stops {machine} volume={backup.volume} />
      <label class="flex min-h-11 cursor-pointer items-center gap-3 mid:min-h-7">
        <input type="checkbox" bind:checked={first} class="size-4 shrink-0 cursor-[inherit] accent-accent-fill" />
        <span>Back up what is in it now first</span>
      </label>
      <p class="text-label text-muted">
        If the app has another version now than it had then, put the old tag back in its quadlet first. Don't restart it for that: after the restore
        it starts with that version.
      </p>
    </ConfirmDialog>
  {:else}
    <ConfirmDialog title="the backup of {backup.volume}" act={() => remove(backup)} close={() => (asked = undefined)}>
      <p>It's from {taken(backup.at)}, and can't be brought back. The volume itself isn't touched.</p>
    </ConfirmDialog>
  {/if}
{/if}
