<script lang="ts">
  import { addSync, addValue, setSync, syncKey } from "../../api/client.ts";
  import type { GitSync, Machine } from "../../api/types.ts";
  import { syncedFolder } from "../../syncs.ts";
  import Button from "../../ui/Button.svelte";
  import Combobox from "../../ui/Combobox.svelte";
  import Command from "../../ui/Command.svelte";
  import Field from "../../ui/Field.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { choices, secretFor, takesKey } from "./syncs.ts";

  interface Props {
    machine: Machine;
    old: boolean;
    /** The one to change. */
    sync?: GitSync;
    close: () => void;
    saved: (folder: string) => Promise<void>;
  }
  let { machine, old, sync, close, saved }: Props = $props();

  // The form is about what was there when it was opened.
  // svelte-ignore state_referenced_locally
  const often = choices(sync);
  // svelte-ignore state_referenced_locally
  let [folder, remote, branch, path] = $state([sync?.folder ?? "", sync?.remote ?? "", sync?.branch ?? "main", sync?.path ?? ""]);
  let chosen = $state(0);
  /** Null until someone types something else than what is suggested. */
  // svelte-ignore state_referenced_locally
  let named = $state<string | null>(sync ? (sync.secret ?? "") : null);
  let token = $state("");
  let shown = $state.raw<{ secret: string; key: string }>();
  let busy = $state<"save" | "key">();
  let problem = $state.raw<{ title: string; error: Error }>();

  const at = $derived(folder.trim().replace(/^\/+|\/+$/g, ""));
  const byKey = $derived(takesKey(remote));
  // Without a token most repositories can still be read, but by ssh none of them.
  const secret = $derived((named ?? (byKey && at ? secretFor(at, true) : "")).trim());
  const secrets = $derived(machine.supplies?.secrets.map(({ name }) => name) ?? []);
  const exists = $derived(secrets.includes(secret));
  const from = $derived(sync ? undefined : syncedFolder(machine, at));

  async function key() {
    if (busy) return;
    [busy, problem, shown] = ["key", undefined, undefined];
    const name = secret;
    try {
      shown = { secret: name, key: await syncKey(machine.id, name, !exists) };
      // It stays this one, whatever the folder is called in the end.
      named = name;
    } catch (e) {
      problem = { title: exists ? "Can't show the key" : "Can't make a key", error: e as Error };
    }
    busy = undefined;
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    [busy, problem] = ["save", undefined];
    const { label: _, ...schedule } = often[chosen]!;
    const wanted = { remote, branch, path, secret: secret || null, schedule };
    try {
      if (byKey === false && secret && !exists && token) {
        await addValue(machine.id, "secrets", { name: secret, value: token });
        token = "";
      }
      await (sync ? setSync(machine.id, sync.file, wanted) : addSync(machine.id, { folder: at, ...wanted }));
      await saved(at);
    } catch (e) {
      problem = { title: sync ? "Can't change it" : "Can't add it", error: e as Error };
    }
    busy = undefined;
  }

  const BOX = { autocapitalize: "off", autocomplete: "off", spellcheck: false } as const;
</script>

<form onsubmit={save} class="flex max-w-150 flex-col gap-4 rounded-box border border-line-strong bg-surface p-5">
  <h3 class="text-heading font-bold wrap-anywhere">{sync ? sync.folder : "Add a folder from git"}</h3>
  {#if !sync}
    <Field
      label="Folder on {machine.id}"
      hint={from ? `${from} comes from git already.` : "A new one in the quadlet folder, such as media. Everything in it comes from the repository."}
    >
      {#snippet children(box)}
        <input {...box} {...BOX} bind:value={folder} required />
      {/snippet}
    </Field>
  {/if}
  <Field label="Repository" hint="Such as git@github.com:me/quadlets.git, or https://github.com/me/quadlets.git">
    {#snippet children(box)}
      <input {...box} {...BOX} bind:value={remote} required />
    {/snippet}
  </Field>
  <Field label="Branch">
    {#snippet children(box)}
      <input {...box} {...BOX} bind:value={branch} required />
    {/snippet}
  </Field>
  <Field label="Folder in the repository (optional)" hint="Such as machines/nas. Leave it empty if all of the repository is for this folder.">
    {#snippet children(box)}
      <input {...box} {...BOX} bind:value={path} />
    {/snippet}
  </Field>

  {#if byKey}
    <Field
      label="Key"
      hint={!secret || exists
        ? `A podman secret on ${machine.id} with a private key.`
        : `${machine.id} has no secret of this name yet. Make a key: it's kept there as this secret, and only its public half is shown.`}
    >
      {#snippet children(box)}
        <Combobox {...box} {...BOX} bind:value={() => named ?? secret, (to) => (named = to)} options={secrets} what="secrets" required />
      {/snippet}
    </Field>
    <div class="flex flex-col gap-3" role="status">
      <div>
        <Button disabled={old || !secret} busy={busy === "key"} onclick={key}>
          {busy === "key" ? (exists ? "Reading…" : "Making…") : exists ? "Show its public key" : "Make a key"}
        </Button>
      </div>
      {#if shown?.secret === secret}
        <p>
          Give this to the git server, for this repository only. It just needs to read. On GitHub that's in the repository
          under Settings, Deploy keys.
        </p>
        <Command text={shown.key} />
      {/if}
    </div>
  {:else if byKey === false}
    <Field
      label="Token (optional)"
      hint={secret && !exists
        ? `${machine.id} has no secret of this name yet. It's made with what you type below.`
        : `The name of a podman secret on ${machine.id} that has the token. Not needed if everyone can read the repository.`}
    >
      {#snippet children(box)}
        <Combobox
          {...box}
          {...BOX}
          bind:value={() => named ?? "", (to) => (named = to)}
          options={secrets}
          what="secrets"
          placeholder={at ? secretFor(at, false) : undefined}
        />
      {/snippet}
    </Field>
    {#if secret && !exists}
      <Field label="The token itself" hint="It just needs to read this repository.">
        {#snippet children(box)}
          <input {...box} {...BOX} autocomplete="new-password" type="password" bind:value={token} required />
        {/snippet}
      </Field>
    {/if}
  {/if}

  <Field label="How often" hint="{machine.id} looks for new commits by its own clock.">
    {#snippet children(box)}
      <select {...box} bind:value={chosen}>
        {#each often as { label }, i (i)}<option value={i}>{label}</option>{/each}
      </select>
    {/snippet}
  </Field>

  {#if problem}<ProblemNotice title={problem.title} problem={problem.error} />{/if}
  <div class="flex flex-wrap items-center gap-2">
    <Button type="submit" look="main" busy={busy === "save"} disabled={old || !!from || (byKey === true && !exists)}>
      {busy === "save" ? "Saving…" : sync ? "Save" : "Add and sync"}
    </Button>
    <Button disabled={busy === "save"} onclick={close}>Cancel</Button>
    {#if byKey && secret && !exists}<p class="text-label text-muted">Make a key first.</p>{/if}
  </div>
  {#if sync}<p class="text-label text-muted">This counts from the next sync on.</p>{/if}
</form>
