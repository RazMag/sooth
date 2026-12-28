<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import { checkUnit } from "../../api/client.ts";
  import type { Kind } from "../../api/types.ts";
  import { router } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { fileName, HAS_IMAGE, KINDS, STARTS, template } from "../../templates.ts";
  import { syncedFolder } from "../../syncs.ts";
  import Button from "../../ui/Button.svelte";
  import Field from "../../ui/Field.svelte";
  import CommitNotice from "./CommitNotice.svelte";
  import FileEditor from "./FileEditor.svelte";
  import { filters } from "./filters.svelte.ts";
  import FolderField from "./FolderField.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  let chosen = $state(filters.machine);
  let kind = $state<Kind>("container");
  let name = $state("");
  let image = $state("");
  let folder = $state("");
  let busy = $state(false);
  let problem = $state.raw<Error>();
  /** It's there, but systemd couldn't read it. */
  let unread = $state.raw<{ file: string; machine: string; problem: Error }>();

  const online = $derived(machines.all.filter((m) => m.link.state === "online"));
  const machine = $derived(online.find((m) => m.id === chosen) ?? online[0]);
  const file = $derived(fileName(name, kind));
  const at = $derived(folder.trim().replace(/^\/+|\/+$/g, ""));
  const path = $derived(at ? `${at}/${file}` : file);
  const synced = $derived(machine && syncedFolder(machine, at));
  /** One that was committed, and that the machine is getting now. */
  let coming = $state.raw<{ machine: string; file: string; commit: string }>();
  const arrived = $derived(
    coming && machines.all.find(({ id }) => id === coming!.machine)?.units.some(({ file }) => file === coming!.file),
  );
  $effect(() => {
    if (coming && arrived && commits.of(coming.machine, coming.commit)?.state !== "busy") router.go(filters.unit(coming));
  });

  async function go(event: SubmitEvent) {
    event.preventDefault();
    if (!machine || busy) return;
    busy = true;
    problem = unread = coming = undefined;
    const address = { machine: machine.id, file };
    const text = template(kind, file.slice(0, -kind.length - 1), image.trim());
    try {
      // Whether the name and the folder can be used is for the server to say.
      await checkUnit(address.machine, file, text, { newIn: at });
      if (router.creating) edit.create(address, at, text);
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }

  // A template with an @ needs a name behind it to be started.
  const canStart = (file: string) =>
    STARTS.some((kind) => file.endsWith(`.${kind}`)) && !file.includes("@");

  async function save(start: boolean) {
    const address = edit.at;
    if (!address || !(await edit.save())) return;
    const { failure: failed, commit } = edit;
    edit.close();
    if (commit) {
      coming = { ...address, commit };
      void commits.follow(address.machine, commit);
      return;
    }
    if (failed) {
      unread = { ...address, problem: failed };
      return;
    }
    router.go(filters.unit(address));
    if (start) void actions.run(address, "start");
  }
</script>

<div class="flex min-h-0 flex-1 flex-col px-4 pt-4 pb-24 mid:px-5 mid:pb-5">
  <a href={filters.list} class="mb-2 flex min-h-11 items-center gap-1.5 self-start font-medium text-accent mid:min-h-0 wide:hidden">
    <ArrowLeft size={18} aria-hidden="true" /> Apps
  </a>
  <h2 class="text-panel tracking-[-0.015em] outline-none" tabindex="-1" data-title>New quadlet</h2>
  <div class="-mx-1 min-h-0 flex-1 px-1 pt-4 mid:overflow-y-auto">
    {#if edit.folder !== undefined && edit.at}
      {const { machine, file } = $derived(edit.at)}
      <FileEditor
        {machine}
        path={edit.folder ? `${edit.folder}/${file}` : file}
        then={canStart(file) ? "start" : undefined}
        {save}
      />
    {:else}
      <div role="status" class="mb-4 empty:hidden">
        {#if coming}<CommitNotice machine={coming.machine} commit={coming.commit} />{/if}
      </div>
      {#if unread}
        <div class="mb-4 flex flex-col gap-2">
          <ProblemNotice title="Created, but systemd doesn't know it yet" problem={unread.problem} />
          <a href={filters.unit(unread)} class="self-start font-medium text-accent hover:underline">Open {unread.file}</a>
        </div>
      {/if}
      <form onsubmit={go} class="flex max-w-110 flex-col gap-4">
        <Field label="Machine" hint={online.length === 0 ? "No machine is online." : undefined}>
          {#snippet children(box)}
            <select {...box} value={machine?.id} onchange={(e) => (chosen = e.currentTarget.value)}>
              {#each online as { id }}<option>{id}</option>{/each}
            </select>
          {/snippet}
        </Field>
        <Field label="Kind">
          {#snippet children(box)}
            <select {...box} bind:value={kind}>
              {#each KINDS as { kind, label }}<option value={kind}>{label}</option>{/each}
            </select>
          {/snippet}
        </Field>
        <Field label="Name" hint={name.trim() ? `The file is ${path}` : undefined}>
          {#snippet children(box)}
            <input {...box} bind:value={name} required autocapitalize="off" autocomplete="off" spellcheck="false" />
          {/snippet}
        </Field>
        {#if HAS_IMAGE.includes(kind)}
          <Field label="Image" hint="With its registry, such as docker.io/library/caddy:2">
            {#snippet children(box)}
              <input {...box} bind:value={image} required autocapitalize="off" autocomplete="off" spellcheck="false" />
            {/snippet}
          </Field>
        {/if}
        <FolderField folders={machine?.folder.folders ?? []} bind:value={folder} />
        {#if synced !== undefined}<p>The folder {synced} comes from git, so this becomes a commit.</p>{/if}
        {#if problem}<ProblemNotice title="Can't create {file}" {problem} />{/if}
        <div class="flex gap-2">
          <Button type="submit" look="main" {busy} disabled={!machine}>{busy ? "Checking…" : "Continue"}</Button>
          <Button onclick={() => router.go(filters.list)}>Cancel</Button>
        </div>
        <p class="text-label text-muted">Nothing is written yet. Next you can edit the file.</p>
      </form>
    {/if}
  </div>
</div>
