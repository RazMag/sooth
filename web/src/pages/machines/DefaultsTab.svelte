<script lang="ts">
  import { checkFile, machineDefaults, removeFile } from "../../api/client.ts";
  import type { Kind, Machine, MachineDefault } from "../../api/types.ts";
  import { audience, defaultPath, inOrder, isAlert, later, reach, reached } from "../../defaults.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { machineHref } from "../../router.svelte.ts";
  import { KINDS, SECTION } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Field from "../../ui/Field.svelte";
  import Notice from "../../ui/Notice.svelte";
  import { filters } from "../apps/filters.svelte.ts";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import DropInBox from "../apps/DropInBox.svelte";
  import FileEditor from "../apps/FileEditor.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { finish } from "../apps/saving.ts";
  import RestartNotice from "../RestartNotice.svelte";

  let { machine, old }: { machine: Machine; old: boolean } = $props();
  type About = Pick<MachineDefault, "path" | "kind" | "beginning">;

  let all = $state.raw<MachineDefault[]>();
  /** Whether there are some that belong to alerts. Those have a tab of their own. */
  let alerts = $state(false);
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  let removing = $state.raw<MachineDefault>();
  /** The last change, until the next one. `had` are the files of those it applied to before. */
  let changed = $state.raw<{ about: About; had: string[]; what: string; problem?: Error }>();

  /** The form for a new one. */
  let naming = $state(false);
  let kind = $state<Kind>("container");
  let name = $state("defaults");
  let busy = $state(false);
  let problem = $state.raw<Error>();
  const path = $derived(defaultPath(kind, name));

  /** The one that is being edited here. */
  const open = $derived(edit.at?.machine === machine.id && edit.beside?.what === "default" ? edit.beside : undefined);
  const making = $derived(open && edit.isNew ? open : undefined);
  const quadlets = $derived(filters.quadlets({ machine: machine.id, file: "" }));
  const users = $derived.by(() => {
    if (!changed) return [];
    const { about, had } = changed;
    return machine.units.filter((unit) => had.includes(unit.file) || unit.dropIns.includes(about.path));
  });

  // The event stream has only their names, but replaces the folder when a text changes.
  const folder = $derived(machine.folder);
  $effect(() => {
    void [attempt, folder];
    let current = true;
    machineDefaults(machine.id).then(
      (now) => {
        if (current) show(now);
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  function show(now: MachineDefault[]) {
    [all, failed] = [inOrder(now.filter((one) => !isAlert(one))), undefined];
    alerts = now.some(isAlert);
    if (open) edit.seen(now.find((one) => one.path === open.path) ?? null);
  }

  const files = (about: About) => reach(machine.units, about).on.map(({ file }) => file);

  function begin(one: MachineDefault) {
    changed = undefined;
    naming = false;
    edit.beginDefault(machine.id, one);
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    problem = undefined;
    const [about, text] = [{ path, kind, beginning: "" }, `[${SECTION[kind]}]\n`];
    try {
      // Whether the name can be used is for the server to say.
      await checkFile(machine.id, { path, text, new: true });
      naming = false;
      edit.createDefault(machine.id, about, text);
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }

  async function save(about: About) {
    const had = files(about);
    const saved = await finish({ machine: machine.id, file: about.path }, false, async () => show(await machineDefaults(machine.id)));
    if (saved) changed = { about, had, what: "Saved.", problem: saved.problem };
  }

  async function remove(one: MachineDefault) {
    const had = files(one);
    await removeFile(machine.id, one);
    changed = { about: one, had, what: "Removed." };
  }
</script>

{#snippet editor(about: About)}
  <FileEditor machine={machine.id} path={about.path} save={() => save(about)} />
{/snippet}

<div class="flex flex-col gap-6">
  <div class="max-w-150">
    <p>Settings that many quadlets on {machine.id} share, such as a time zone or a memory limit.</p>
    <p class="mt-1 text-label text-muted">
      They win over what a quadlet says itself. For an exception, give the quadlet a drop-in with the same file name,
      which takes the place of the one here.
    </p>
  </div>
  {#if failed}
    <LoadProblem title="Can't show the defaults" problem={failed} again={() => attempt++} />
  {/if}
  {#if changed?.problem}
    <Notice tone="bad" title="Saved, but systemd still uses the old version">
      <ErrorText text={changed.problem.message} />
    </Notice>
  {:else if changed}
    {const wait = $derived(later(changed.about.kind))}
    {#key changed}
      <RestartNotice machine={machine.id} said={wait ? `${changed.what} ${wait}` : changed.what} what="the change" users={wait ? [] : users} {old} />
    {/key}
  {/if}
  {#if all}
    {#each all as one (one.path)}
      <section class="flex flex-col gap-2">
        <div>
          <p class="font-medium">For {audience(one)}</p>
          <!-- Podman ignores one it can't read. -->
          {#if one.problems.length === 0}<p class="text-label text-muted">{reached(machine.units, one)}</p>{/if}
        </div>
        {#if !making && open?.path === one.path}
          {@render editor(one)}
        {:else}
          <DropInBox {one} {quadlets} free={!old && !edit.at} begin={() => begin(one)} remove={() => (removing = one)} />
        {/if}
      </section>
    {:else}
      {#if !making && !naming}<p class="text-muted">There are none so far.</p>{/if}
    {/each}
    {#if alerts}
      <p class="text-label text-muted">
        Those for alerts are under <a href={machineHref(machine.id, "alerts")} class="font-medium text-accent hover:underline">Alerts</a>.
      </p>
    {/if}
    {#if making}
      <section class="flex flex-col gap-2">
        <p class="font-medium">For {audience(making)}</p>
        {@render editor(making)}
      </section>
    {:else if naming}
      <form onsubmit={create} class="flex max-w-110 flex-col gap-4">
        <Field label="For every">
          {#snippet children(box)}
            <select {...box} bind:value={kind}>
              {#each KINDS as { kind, label }}<option value={kind}>{label}</option>{/each}
            </select>
          {/snippet}
        </Field>
        <Field label="Name" hint="The file is {path}">
          {#snippet children(box)}
            <input {...box} bind:value={name} required autocapitalize="off" autocomplete="off" spellcheck="false" />
          {/snippet}
        </Field>
        {#if problem}<ProblemNotice title="Can't create it" {problem} />{/if}
        <div class="flex gap-2">
          <Button type="submit" {busy}>{busy ? "Checking…" : "Continue"}</Button>
          <Button onclick={() => (naming = false)}>Cancel</Button>
        </div>
        <p class="text-label text-muted">Nothing is written yet. Next you can edit the file.</p>
      </form>
    {:else if !edit.at}
      <div>
        <Button
          disabled={old}
          onclick={() => {
            changed = problem = undefined;
            naming = true;
          }}
        >
          Add defaults
        </Button>
      </div>
    {/if}
  {:else if !failed}
    <p class="text-muted">Loading…</p>
  {/if}
</div>

{#if removing}
  {const one = $derived(removing)}
  <ConfirmDialog title="these defaults" act={() => remove(one)} close={() => (removing = undefined)}>
    <p>
      The file <span class="font-mono text-label wrap-anywhere">{one.path}</span> is removed from {machine.id}. This can't
      be undone.
    </p>
    {#if one.problems.length === 0}<p>{reached(machine.units, one)}</p>{/if}
  </ConfirmDialog>
{/if}
