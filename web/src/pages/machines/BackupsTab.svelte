<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { setBackupFolder } from "../../api/client.ts";
  import type { Machine } from "../../api/types.ts";
  import { resourceHref } from "../../router.svelte.ts";
  import { Copies, jobs } from "../../state/backups.svelte.ts";
  import { plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Field from "../../ui/Field.svelte";
  import { bytes } from "../../usage.ts";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import BackupList from "../backups/BackupList.svelte";
  import JobNotice from "../backups/JobNotice.svelte";

  let { machine, old }: { machine: Machine; old: boolean } = $props();
  const form = $props.id();

  const copies = new Copies();
  onDestroy(() => copies.stop());
  const mine = $derived(jobs.all.filter((job) => job.machine === machine.id));
  const over = $derived(mine.filter((job) => job.over).length);
  $effect(() => {
    void over;
    const { id } = machine;
    if (!old) untrack(() => void copies.load(id));
  });
  const known = $derived(copies.all[machine.id]);
  const found = $derived(known?.found);
  const reload = () => void copies.load(machine.id);

  const facts = $derived(
    found
      ? [
          { label: "Folder", value: found.folder },
          ...(found.free === null ? [] : [{ label: "Free on its disk", value: bytes(found.free) }]),
          ...(found.problem ? [] : [{ label: "Taken up", value: found.files.length === 0 ? "Nothing" : `${bytes(found.files.reduce((sum, { size }) => sum + size, 0))} by ${plural(found.files.length, "backup")}` }]),
        ]
      : [],
  );

  let changing = $state(false);
  let folder = $state("");
  let busy = $state<"save" | "usual">();
  let problem = $state.raw<Error>();
  function change() {
    [folder, problem, changing] = [found?.chosen ? found.folder : "", undefined, true];
  }
  async function set(to: string | null) {
    busy = to === null ? "usual" : "save";
    problem = undefined;
    try {
      await setBackupFolder(machine.id, to);
      changing = false;
      reload();
    } catch (e) {
      problem = e as Error;
    }
    busy = undefined;
  }
</script>

<div class="flex flex-col gap-4">
  <div class="max-w-150">
    <p>
      Copies of volumes on {machine.id}. You make them in Resources, for <a
        href="{resourceHref({ kind: 'volumes' })}?{new URLSearchParams({ q: machine.id })}"
        class="font-medium text-accent hover:underline">each volume</a
      >, and before a switch to another version, under Updates.
    </p>
    <p class="mt-1 text-label text-muted">
      They are for going back after an update. If they are on the same disk as the volumes, they don't replace regular backups. Sooth never removes one by
      itself.
    </p>
  </div>
  {#each mine as job (job.id)}<JobNotice {job} {machine} />{/each}

  {#if known?.failed && !old}
    <LoadProblem title="Can't show the backups" problem={known.failed} again={reload} />
  {:else if !found}
    <p class="max-w-150 text-muted">{old ? `Sooth can't reach ${machine.id}, so it can't show its backups.` : "Loading…"}</p>
  {:else}
    <section class="rounded-box border border-line-strong bg-surface p-5" aria-label="Backup folder">
      <Facts {facts} />
      <div class="mt-4"><Button onclick={change} disabled={old}>Change folder</Button></div>
    </section>
    {#if found.running && mine.every((job) => job.over)}
      <p role="status">A backup or restore is running. What it has stopped starts again afterwards.</p>
    {/if}
    {#if found.problem}
      <LoadProblem title="Can't read the backup folder" problem={new Error(found.problem)} again={reload} />
    {:else if found.files.length === 0}
      <p class="text-muted">There are no backups so far.</p>
    {:else}
      <BackupList {machine} files={found.files} several {old} busy={false} changed={reload} />
    {/if}
  {/if}
</div>

{#if changing}
  <Dialog title="Backup folder on {machine.id}" close={() => (changing = false)} busy={!!busy}>
    <form id={form} onsubmit={(event) => (event.preventDefault(), void set(folder.trim()))} class="flex flex-col gap-3">
      <Field label="Folder" hint="Its full path, such as /mnt/disk/backups. If only the last part is missing, Sooth makes it.">
        {#snippet children(box)}
          <!-- svelte-ignore a11y_autofocus (that's what it's opened for) -->
          <input {...box} bind:value={folder} autofocus required autocapitalize="off" autocomplete="off" spellcheck="false" readonly={!!busy} />
        {/snippet}
      </Field>
      <p class="text-label text-muted">
        {#if found && found.files.length > 0}
          What is in the old folder stays there, and isn't listed here any more unless you move it yourself.
        {/if}
        If several machines use the same network drive, give each a folder of its own.
      </p>
    </form>
    {#if problem}<ProblemNotice title="Can't use this folder" {problem} />{/if}
    {#snippet buttons()}
      {#if found?.chosen}
        <Button onclick={() => set(null)} busy={busy === "usual"} disabled={busy === "save"}>Use ~/sooth-backups</Button>
      {/if}
      <Button onclick={() => (changing = false)} disabled={!!busy}>Cancel</Button>
      <Button type="submit" {form} look="main" busy={busy === "save"} disabled={!folder.trim() || busy === "usual"}>
        {busy === "save" ? "Saving…" : "Save"}
      </Button>
    {/snippet}
  </Dialog>
{/if}
