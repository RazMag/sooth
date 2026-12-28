<script lang="ts">
  import { envFiles, removeEnv } from "../../api/client.ts";
  import type { EnvFile, EnvFiles, Unit } from "../../api/types.ts";
  import { highlightEnv } from "../../highlight.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed, nameOf } from "../../status.ts";
  import { ENV } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Path from "../../ui/Path.svelte";
  import Complaints from "./Complaints.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import FileEditor from "./FileEditor.svelte";
  import LoadProblem from "./LoadProblem.svelte";
  import { finish, type Saved } from "./saving.ts";
  import SavedNotice from "./SavedNotice.svelte";
  import UnitLinks from "./UnitLinks.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
    /** The folder from git that it's in. */
    synced?: string;
  }
  let { address, unit, online, synced }: Props = $props();

  let found = $state.raw<EnvFiles>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  /** After saving, until the next edit. */
  let saved = $state.raw<Saved>();
  let removing = $state.raw<EnvFile>();

  const name = $derived(nameOf(unit.file));
  /** That would be two files, and only one of them belongs into the repository. */
  const why = $derived(
    synced === undefined ? undefined : `The folder ${synced} comes from git, so change the EnvironmentFile= line in the quadlet.`,
  );
  const restartable = $derived(allowed(unit.state).includes("restart"));
  const making = $derived(edit.isOf(address) && edit.isNew ? edit.beside : undefined);

  // The quadlet says which files they are, so they're read again when it changes.
  // Nothing tells us of a change of the files themselves: saving notices it.
  const file = $derived(unit.file);
  $effect(() => {
    void [attempt, unit];
    let current = true;
    envFiles(address.machine, file).then(
      (now) => {
        if (!current) return;
        [found, failed] = [now, undefined];
        const path = edit.isOf(address) ? edit.beside?.path : undefined;
        const edited = now.files.find((file) => path && file.path === path);
        if (edited && (edited.file || edited.missing)) edit.seen(edited.file);
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  async function save(restart: boolean) {
    saved = await finish(address, restart, async () => {
      found = await envFiles(address.machine, file);
    });
  }

  function begin(one: EnvFile) {
    saved = undefined;
    if (one.path && one.file) edit.begin(address, one.file, { what: "env", path: one.path });
  }

  function create(path: string, quadlet?: string) {
    saved = undefined;
    edit.createBeside(address, { what: "env", path, quadlet }, ENV);
  }

  async function remove({ written, file: env }: EnvFile) {
    await removeEnv(address.machine, file, { written, hash: env?.hash ?? null, quadlet: found?.quadlet ?? "" });
    saved = { restart: false };
  }
</script>

{#snippet editor(path: string)}
  <FileEditor machine={address.machine} {path} then={restartable ? "restart" : undefined} {save} />
{/snippet}

<div class="flex flex-col gap-4">
  {#if failed}
    <LoadProblem title="Can't show the env file" problem={failed} again={() => attempt++} />
  {/if}
  <SavedNotice {saved} {unit} machine={address.machine} />
  {#if synced !== undefined && found && found.files.length > 0}
    <p class="max-w-150 text-label text-muted">
      The folder {synced} comes from git. An env file that is in the repository is committed when you change it. One that
      isn't stays on {address.machine}.
    </p>
  {/if}
  {#if found?.new === null}
    <Notice tone="bad" title="Podman can't read {unit.file}">
      <p>Env files can't be added or removed until the quadlet is fixed.</p>
    </Notice>
  {/if}
  {#if making}
    {#if making.quadlet}
      <p>The quadlet gets a line for this file, so that {name} uses it.</p>
    {/if}
    {@render editor(making.path)}
  {:else if found}
    {#each found.files as one (one.written)}
      <section class="flex flex-col gap-2">
        {#if one.path && edit.is(address, one.path)}
          {@render editor(one.path)}
        {:else if one.path && one.file}
          {#if one.file.problems.length > 0}
            <Notice tone="bad" title="Podman can't read this file">
              <Complaints all={one.file.problems} />
              <p class="mt-1">Until this is fixed, {name} can't start.</p>
            </Notice>
          {/if}
          <CodeBox name={one.path} lines={highlightEnv(one.file.text)} wrong={one.file.problems.map((p) => p.line)}>
            {#snippet action()}
              <div class="flex gap-2">
                <Button onclick={() => begin(one)} disabled={!online}>Edit</Button>
                {@render take(one)}
              </div>
            {/snippet}
          </CodeBox>
        {:else if one.path && one.missing}
          <Notice tone="bad" title="{one.path} is missing">
            <p>{name} can't start without it.</p>
            <div class="mt-2 flex gap-2">
              <Button onclick={() => create(one.path!)} disabled={!online}>Create it</Button>
              {@render take(one)}
            </div>
          </Notice>
        {:else}
          <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-box border border-line-strong px-4 py-3">
            <div class="min-w-0">
              <p class="font-mono text-label wrap-anywhere">{one.path ?? one.place}</p>
              <p>
                {#if one.path}
                  Sooth can't show it. It isn't text, too large, or not readable for sooth.
                {:else if one.place.startsWith("/")}
                  It's outside the quadlet folder. Sooth only opens files in there.
                {:else}
                  Only systemd knows where this leads.
                {/if}
              </p>
            </div>
            {@render take(one)}
          </div>
        {/if}
        {#if one.usedBy.length > 0}
          <div>
            <h3 class="text-label font-medium text-muted">Also used by</h3>
            <UnitLinks machine={address.machine} files={one.usedBy} />
          </div>
        {/if}
      </section>
    {:else}
      <p>
        {name} has no env file. It's for environment variables that shouldn't be in the quadlet, such as passwords.
      </p>
      {#if found.new && found.there}
        {const file = $derived(found.new.split("/").at(-1))}
        <p>
          There is a file <Path path={found.new} /> already, but {name} doesn't use it. If it should, add this line to the
          quadlet, under [Container]:
        </p>
        <p><Path path="EnvironmentFile=./{file}" /></p>
      {:else if found.new}
        {const path = $derived(found.new)}
        <div>
          <Button onclick={() => create(path, found!.quadlet)} disabled={!online || synced !== undefined} title={why}>Create an env file</Button>
        </div>
      {/if}
    {/each}
  {/if}
</div>

{#snippet take(one: EnvFile)}
  <!-- A line in a drop-in is changed there. -->
  {#if one.inQuadlet}
    <Button onclick={() => (removing = one)} disabled={!online || synced !== undefined || !found?.new || edit.isOf(address)} title={why}>Remove</Button>
  {/if}
{/snippet}

{#if removing}
  {const one = $derived(removing)}
  <ConfirmDialog title="the env file" act={() => remove(one)} close={() => (removing = undefined)}>
    <p>
      The line for <span class="font-mono text-label wrap-anywhere">{one.path ?? one.place}</span> is taken out of
      {unit.file}, so {name} loses these variables.
    </p>
    {#if one.usedBy.length > 0}
      <p>The file stays, because {one.usedBy.map(nameOf).join(", ")} {one.usedBy.length > 1 ? "use" : "uses"} it too.</p>
    {:else if one.file}
      <p>The file is removed from {address.machine} too. This can't be undone.</p>
    {:else if !one.missing}
      <p>The file itself stays.</p>
    {/if}
  </ConfirmDialog>
{/if}
