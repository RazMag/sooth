<script lang="ts">
  import { addMachine, hostKey, testMachine, trustKey } from "../../api/client.ts";
  import type { HostKey as Key, Tested } from "../../api/types.ts";
  import { machineHref, router } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { health, HELP, plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Field from "../../ui/Field.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import HostKey from "./HostKey.svelte";
  import { suggestName } from "./name.ts";

  let { close }: { close: () => void } = $props();
  const form = $props.id();

  let typed = $state("");
  const ssh = $derived(typed.trim());
  /** What came of trying, and for which address. */
  let tried = $state.raw<{ ssh: string; tested: Tested; key?: Key }>();
  const now = $derived(tried?.ssh === ssh ? tried : undefined);
  /** A key to compare comes before everything else. */
  const key = $derived(now?.key);
  const ready = $derived(now !== undefined && !key);

  let named = $state<string>();
  const facts = $derived(now?.tested.result === "works" ? now.tested.facts : undefined);
  const name = $derived(named ?? suggestName(ssh, facts?.hostname));

  let doing = $state<"connect" | "add">();
  let problem = $state.raw<{ title: string; error: Error }>();

  // It's there once the server says so.
  let added = $state<string>();
  $effect(() => {
    if (!added || !machines.all.some(({ id }) => id === added)) return;
    close();
    router.go(machineHref(added));
  });

  async function connect(trusted?: Key) {
    const address = ssh;
    doing = "connect";
    problem = undefined;
    try {
      if (trusted) await trustKey(address, trusted.fingerprint);
      const tested = await testMachine(address);
      const unknown = tested.result === "failed" && tested.problem === "unknownKey";
      tried = { ssh: address, tested, key: unknown ? await hostKey(address) : undefined };
    } catch (e) {
      tried = undefined;
      problem = { title: `Can't connect to ${address}`, error: e as Error };
    }
    doing = undefined;
  }

  async function add() {
    doing = "add";
    problem = undefined;
    try {
      await addMachine({ name, ssh });
      added = name;
    } catch (e) {
      problem = { title: `Can't add ${name}`, error: e as Error };
      doing = undefined;
    }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // Trusting a key takes its button: Enter is pressed too easily.
    if (doing || key) return;
    if (ready) void add();
    else void connect();
  }
</script>

<Dialog title="Add a machine" {close} busy={doing === "add"}>
  <form id={form} onsubmit={submit} class="flex flex-col gap-3">
    <Field
      label="SSH address"
      hint="What you'd type after ssh: user@host, or a name from ~/.ssh/config. Ports and keys belong in that file, on the machine sooth runs on."
    >
      {#snippet children(box)}
        <!-- svelte-ignore a11y_autofocus (that's what it's opened for) -->
        <input
          {...box}
          bind:value={typed}
          autofocus
          required
          readonly={doing !== undefined}
          inputmode="url"
          autocapitalize="off"
          autocomplete="off"
          spellcheck="false"
        />
      {/snippet}
    </Field>
    <!-- Read out when it changes. -->
    <div role="status" class="flex flex-col gap-3 empty:hidden">
      {#if key}
        <HostKey name={ssh} {key} />
      {:else if now?.tested.result === "works"}
        <div>
          <Status word="It works" tone="ok" />
          <p>
            {facts!.system}, podman {facts!.podman ?? "not installed"}, {plural(now.tested.quadlets, "quadlet")} so far.
          </p>
        </div>
        {#each health(facts!).filter(({ ok }) => !ok) as { name, word, text } (name)}
          <div>
            <Status word="{name}: {word.toLowerCase()}" tone="warn" />
            <p class="text-label text-muted">{text}</p>
          </div>
        {/each}
      {:else if now}
        <Notice tone="warn" title="Can't connect to {ssh}">
          <ErrorText text={now.tested.message} />
          <p>{HELP[now.tested.problem].text ?? "If it's only switched off, add it anyway. Sooth connects once it's there."}</p>
        </Notice>
      {/if}
    </div>
    {#if ready}
      <Field label="Name" hint="Lowercase letters, digits and -. It can't be changed later.">
        {#snippet children(box)}
          <input
            {...box}
            bind:value={() => name, (text) => (named = text)}
            required
            maxlength="40"
            readonly={doing !== undefined}
            autocapitalize="off"
            autocomplete="off"
            spellcheck="false"
          />
        {/snippet}
      </Field>
    {/if}
  </form>
  {#if problem}<ProblemNotice title={problem.title} problem={problem.error} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={doing === "add"}>Cancel</Button>
    {#if ready && !facts}
      <Button onclick={() => connect()} busy={doing === "connect"} disabled={doing === "add"}>
        {doing === "connect" ? "Connecting…" : "Try again"}
      </Button>
      <Button type="submit" {form} busy={doing === "add"} disabled={!name || doing === "connect"}>
        {doing === "add" ? "Adding…" : "Add anyway"}
      </Button>
    {:else if key}
      <Button look="main" onclick={() => connect(key)} busy={doing !== undefined}>
        {doing ? "Connecting…" : "Trust this key"}
      </Button>
    {:else}
      <Button type="submit" {form} look="main" busy={doing !== undefined} disabled={!ssh || (ready && !name)}>
        {#if doing === "add"}Adding…{:else if doing}Connecting…{:else if ready}Add machine{:else}Connect{/if}
      </Button>
    {/if}
  {/snippet}
</Dialog>
