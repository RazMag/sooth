<script lang="ts">
  import { gitAccess, setGitAccess } from "../../api/client.ts";
  import type { GitAccess, SetGitAccess } from "../../api/types.ts";
  import Button from "../../ui/Button.svelte";
  import Command from "../../ui/Command.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Field from "../../ui/Field.svelte";
  import LoadProblem from "./LoadProblem.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    machine: string;
    /** The quadlet of the sync. */
    sync: string;
    /** Once it's known that sooth can push. */
    works?: () => void;
  }
  let { machine, sync, works }: Props = $props();

  let access = $state.raw<GitAccess>();
  let failed = $state.raw<Error>();
  let problem = $state.raw<Error>();
  let trying = $state(true);
  let token = $state("");
  /** Shows the field for a new one, although there is one. */
  let another = $state(false);

  const own = $derived(access?.publicKey ? "key" : access?.token ? "token" : undefined);

  async function look() {
    trying = true;
    failed = undefined;
    try {
      access = await gitAccess(machine, sync);
      if (!access.problem) works?.();
    } catch (e) {
      failed = e as Error;
    }
    trying = false;
  }
  void look();

  async function set(to: SetGitAccess) {
    if (trying) return;
    trying = true;
    problem = undefined;
    try {
      await setGitAccess(machine, sync, to);
      [token, another] = ["", false];
      await look();
    } catch (e) {
      problem = e as Error;
    }
    trying = false;
  }
</script>

<!-- How sooth itself gets to a repository. The machine has a login of its own, which only reads. -->
<div class="flex flex-col items-start gap-3">
  {#if failed}
    <LoadProblem title="Can't try it" problem={failed} again={look} />
  {:else if !access}
    <p role="status" class="text-muted">Trying to push…</p>
  {:else}
    <div role="status" class="flex w-full flex-col gap-1">
      {#if trying}
        <p class="text-muted">Trying to push…</p>
      {:else if access.problem}
        <p class="font-medium">Sooth can't push to {access.remote}:</p>
        <ErrorText text={access.problem} />
      {:else}
        <p class="font-medium">Sooth can push to {access.remote}.</p>
      {/if}
      <p class="text-label text-muted">
        {#if own}
          It uses a {own} of its own, just for this repository.
        {:else}
          It uses what git does for the user that sooth runs as: {access.bySsh ? "the keys in ~/.ssh" : "the login that git has saved"}.
        {/if}
      </p>
    </div>
    {#if access.publicKey}
      <p>
        {#if access.problem}
          Give this to the git server, for this repository only. It has to be allowed to write. On GitHub that's in the
          repository under Settings, Deploy keys: tick "Allow write access". Then try again.
        {:else}
          Its public half, as the git server has it:
        {/if}
      </p>
      <div class="w-full"><Command text={access.publicKey} /></div>
    {/if}
    {#if !access.bySsh && (another || (access.problem && !access.token))}
      <form
        class="flex w-full max-w-110 flex-col gap-3"
        onsubmit={(event) => {
          event.preventDefault();
          void set({ login: "token", token });
        }}
      >
        <Field label="Token" hint="It has to be allowed to write to this repository. It's kept in a file that only sooth's user can read.">
          {#snippet children(box)}
            <input {...box} type="password" autocomplete="new-password" spellcheck="false" bind:value={token} required />
          {/snippet}
        </Field>
        <div><Button type="submit" busy={trying} disabled={!token.trim()}>Use this token</Button></div>
      </form>
    {/if}
    {#if problem}<ProblemNotice title="Can't change it" {problem} />{/if}
    <div class="flex flex-wrap gap-2">
      <Button onclick={look} busy={trying}>Try again</Button>
      {#if access.bySsh && !access.publicKey}
        <Button onclick={() => set({ login: "key" })} disabled={trying}>Make a key for this</Button>
      {:else if access.token && !another}
        <Button onclick={() => (another = true)} disabled={trying}>Another token</Button>
      {/if}
      {#if own}
        <Button onclick={() => set({ login: "users" })} disabled={trying}>Remove the {own}</Button>
      {/if}
    </div>
  {/if}
</div>
