<script lang="ts">
  import { checkFile, removeFile, unitDetails } from "../../api/client.ts";
  import type { DropIn, Unit, UnitDetails } from "../../api/types.ts";
  import { machineHref, type UnitAddress } from "../../router.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed, nameOf } from "../../status.ts";
  import { SECTION } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import Field from "../../ui/Field.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import DropInBox from "./DropInBox.svelte";
  import FileEditor from "./FileEditor.svelte";
  import { filters } from "./filters.svelte.ts";
  import LoadProblem from "./LoadProblem.svelte";
  import MessageField from "./MessageField.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";
  import { finish, type Saved } from "./saving.ts";
  import SavedNotice from "./SavedNotice.svelte";
  import SharedHint from "./SharedHint.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
    /** The folder from git that it's in. */
    synced?: string;
  }
  let { address, unit, online, synced }: Props = $props();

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

  const inGit = ({ path }: DropIn) => synced !== undefined && path.startsWith(`${synced}/`);
  let message = $state("");

  async function remove(one: DropIn) {
    const { path, hash } = one;
    const commit = await removeFile(address.machine, { path, hash, message: inGit(one) ? message : undefined });
    if (commit) commits.follow(commit);
    saved = { restart: false, commit };
  }

  /** Those for instances of a template aren't. */
  function isDefault(path: string): boolean {
    const folder = path.split("/").at(-2) ?? "";
    return folder === `${unit.kind}.d` || folder.endsWith(`-.${unit.kind}.d`);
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
          <p>
            This one applies to {others(one.path)} on {address.machine}.{#if isDefault(one.path)}{" "}It's one of the
              <a href={machineHref(address.machine, "defaults")} class="font-medium text-accent hover:underline">machine's defaults</a>.{/if}
          </p>
        {/if}
        {#if !making && edit.is(address, one.path)}
          {@render editor(one.path)}
        {:else}
          <DropInBox
            {one}
            quadlets={filters.quadlets(address)}
            free={online && !edit.at}
            begin={() => begin(one)}
            remove={() => {
              message = `Remove ${one.path.split("/").at(-1)} of ${unit.file}`;
              removing = one;
            }}
          />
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
      The file <span class="font-mono text-label wrap-anywhere">{one.path}</span> is removed from {inGit(one) ? `the repository, and then from ${address.machine}.` : `${address.machine}. This can't be undone.`}
    </p>
    {#if one.shared}<p>It applies to {others(one.path)}, not only to {name}.</p>{/if}
    {#if inGit(one)}
      <SharedHint machine={address.machine} path={one.path} done="deleted" />
      <MessageField bind:value={message} />
    {/if}
  </ConfirmDialog>
{/if}
