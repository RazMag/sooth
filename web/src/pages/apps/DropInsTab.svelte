<script lang="ts">
  import { checkFile, removeFile, unitDetails } from "../../api/client.ts";
  import type { DropIn, Unit, UnitDetails } from "../../api/types.ts";
  import { highlight, link } from "../../highlight.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed, nameOf } from "../../status.ts";
  import { SECTION } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import Field from "../../ui/Field.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import FileEditor from "./FileEditor.svelte";
  import { filters } from "./filters.svelte.ts";
  import LoadProblem from "./LoadProblem.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";
  import { finish, type Saved } from "./saving.ts";
  import SavedNotice from "./SavedNotice.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
  }
  let { address, unit, online }: Props = $props();

  let details = $state.raw<UnitDetails>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  /** After saving, until the next edit. */
  let saved = $state.raw<Saved>();
  let removing = $state.raw<DropIn>();

  /** The form for a new one. */
  let naming = $state(false);
  let typed = $state("override");
  let busy = $state(false);
  let problem = $state.raw<Error>();

  const name = $derived(nameOf(unit.file));
  const restartable = $derived(allowed(unit.state).includes("restart"));
  const making = $derived(edit.isOf(address) && edit.isNew ? edit.beside : undefined);
  const path = $derived(
    `${unit.folder && `${unit.folder}/`}${unit.file}.d/${typed.trim().replace(/\.conf$/, "")}.conf`,
  );

  // The event stream replaces the unit when one of its drop-ins changes.
  $effect(() => {
    void attempt;
    let current = true;
    unitDetails(address.machine, unit.file).then(
      (now) => {
        if (!current) return;
        [details, failed] = [now, undefined];
        const path = edit.isOf(address) ? edit.beside?.path : undefined;
        if (path) edit.seen(now.dropIns.find((one) => one.path === path) ?? null);
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  async function save(restart: boolean) {
    saved = await finish(address, restart, async () => {
      details = await unitDetails(address.machine, unit.file);
    });
  }

  function begin(one: DropIn) {
    saved = undefined;
    naming = false;
    edit.begin(address, one, { what: "dropIn", path: one.path });
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    problem = undefined;
    const [at, text] = [path, `[${SECTION[unit.kind]}]\n`];
    try {
      // Whether the name can be used is for the server to say.
      await checkFile(address.machine, { path: at, text, new: true });
      naming = false;
      edit.createBeside(address, { what: "dropIn", path: at }, text);
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }

  async function remove({ path, hash }: DropIn) {
    await removeFile(address.machine, { path, hash });
    saved = { restart: false };
  }

  /** What else a shared one is about, by its folder. */
  function others(path: string): string {
    const folder = path.split("/").at(-2) ?? "";
    const beginning = folder.slice(0, -`.${unit.kind}.d`.length);
    return beginning ? `every ${unit.kind} whose name begins with ${beginning}` : `every ${unit.kind}`;
  }
</script>

{#snippet editor(path: string)}
  <FileEditor machine={address.machine} {path} then={restartable ? "restart" : undefined} {save} />
{/snippet}

<div class="flex flex-col gap-4">
  {#if failed}
    <LoadProblem title="Can't show the drop-ins" problem={failed} again={() => attempt++} />
  {/if}
  <SavedNotice {saved} {unit} />
  {#if making}
    {@render editor(making.path)}
  {/if}
  {#if details}
    {#if details.dropIns.length > 1}
      <p class="text-muted">Podman adds them to the quadlet in this order. Later ones win.</p>
    {/if}
    {#each details.dropIns as one (one.path)}
      <section class="flex flex-col gap-2">
        {#if one.shared}
          <p>This one applies to {others(one.path)} on {address.machine}.</p>
        {/if}
        {#if !making && edit.is(address, one.path)}
          {@render editor(one.path)}
        {:else}
          {#if one.problems.length > 0}
            <Notice tone="bad" title="Podman can't read this file">
              <Complaints all={one.problems} />
              <p class="mt-1">Until this is fixed, podman ignores it.</p>
            </Notice>
          {/if}
          <CodeBox name={one.path} lines={link(highlight(one.text), filters.quadlets(address))} wrong={one.problems.map((p) => p.line)}>
            {#snippet action()}
              <div class="flex gap-2">
                <Button onclick={() => begin(one)} disabled={!online || edit.isOf(address)}>Edit</Button>
                <Button onclick={() => (removing = one)} disabled={!online || edit.isOf(address)}>Remove</Button>
              </div>
            {/snippet}
          </CodeBox>
        {/if}
      </section>
    {:else}
      {#if !making}
        <p>{name} has no drop-ins. A drop-in adds settings to a quadlet, or replaces them, without changing its file.</p>
      {/if}
    {/each}
    {#if naming}
      <form onsubmit={create} class="flex max-w-110 flex-col gap-4">
        <Field label="Name" hint="The file is {path}">
          {#snippet children(box)}
            <input {...box} bind:value={typed} required autocapitalize="off" autocomplete="off" spellcheck="false" />
          {/snippet}
        </Field>
        {#if problem}<ProblemNotice title="Can't create it" {problem} />{/if}
        <div class="flex gap-2">
          <Button type="submit" look="main" {busy}>{busy ? "Checking…" : "Continue"}</Button>
          <Button onclick={() => (naming = false)}>Cancel</Button>
        </div>
      </form>
    {:else if !edit.isOf(address)}
      <div>
        <Button
          disabled={!online}
          onclick={() => {
            saved = problem = undefined;
            naming = true;
          }}
        >
          Add a drop-in
        </Button>
      </div>
    {/if}
  {/if}
</div>

{#if removing}
  {const one = $derived(removing)}
  <ConfirmDialog title="the drop-in" act={() => remove(one)} close={() => (removing = undefined)}>
    <p>
      The file <span class="font-mono text-label wrap-anywhere">{one.path}</span> is removed from {address.machine}. This
      can't be undone.
    </p>
    {#if one.shared}<p>It applies to {others(one.path)}, not only to {name}.</p>{/if}
  </ConfirmDialog>
{/if}
