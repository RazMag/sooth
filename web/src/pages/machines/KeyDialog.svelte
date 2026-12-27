<script lang="ts">
  import { onMount } from "svelte";
  import { hostKey, reconnect, trustKey } from "../../api/client.ts";
  import type { HostKey as Key } from "../../api/types.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import HostKey from "./HostKey.svelte";

  /** For a machine sooth has already, but can't connect to before its key is trusted. */
  let { id, ssh, close }: { id: string; ssh: string; close: () => void } = $props();

  let key = $state.raw<Key>();
  let busy = $state(false);
  let problem = $state.raw<Error>();

  async function ask() {
    problem = undefined;
    key = undefined;
    try {
      key = await hostKey(ssh);
    } catch (e) {
      problem = e as Error;
    }
  }
  onMount(ask);

  async function trust() {
    busy = true;
    problem = undefined;
    try {
      await trustKey(ssh, key!.fingerprint);
      // The page says how that went.
      await reconnect(id);
      close();
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

<Dialog title="The key of {id}" {close} {busy}>
  {#if key}
    <HostKey name={id} {key} />
  {:else if !problem}
    <p role="status">Asking {id} for its key…</p>
  {/if}
  {#if problem}
    <ProblemNotice title={key ? `Can't trust the key of ${id}` : `Can't get the key of ${id}`} {problem} />
    {#if !key}
      <p>You can also connect to it once with ssh, on the machine sooth runs on, and accept its key there.</p>
    {/if}
  {/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    {#if problem}
      <Button look="main" onclick={ask}>Ask again</Button>
    {:else}
      <Button look="main" onclick={trust} {busy} disabled={!key}>{busy ? "Connecting…" : "Trust this key"}</Button>
    {/if}
  {/snippet}
</Dialog>
