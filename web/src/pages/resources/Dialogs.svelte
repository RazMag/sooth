<script module lang="ts">
  import type { ResourceKind } from "../../resources.ts";

  /** Another one, or another value for one there is. */
  export interface Asked {
    what: "add" | "change";
    kind: ResourceKind;
    /** What it's about, if that is known. */
    machine?: string;
    name?: string;
    user?: string;
  }
</script>

<script lang="ts">
  import { addValue, replaceValue, signIn } from "../../api/client.ts";
  import { RESOURCES } from "../../resources.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Field from "../../ui/Field.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  interface Props {
    asked: Asked;
    close: () => void;
    done: (now: { kind: ResourceKind; machine: string; name: string }) => void;
  }
  let { asked, close, done }: Props = $props();
  const form = $props.id();

  // One dialog is only ever about one thing.
  // svelte-ignore state_referenced_locally
  const { kind, what, machine: at, name: known } = asked;
  const online = $derived(machines.all.filter((m) => m.link.state === "online" && m.supplies));
  let chosen = $state(at);
  const machine = $derived(chosen ?? online[0]?.id ?? "");
  let typed = $state(known ?? "");
  // The way the server does it.
  const name = $derived(kind === "registries" ? typed.trim().replace(/^https:\/\//, "").replace(/\/+$/, "") : typed.trim());
  // svelte-ignore state_referenced_locally
  let user = $state(asked.user ?? "");
  const before =
    kind === "variables" && what === "change"
      ? machines.all.find(({ id }) => id === at)?.supplies?.variables.find((one) => one.name === known)?.value
      : undefined;
  let value = $state(before ?? "");

  let busy = $state(false);
  let problem = $state.raw<Error>();

  const title =
    what === "add" ? (known ? `${RESOURCES[kind].add}: ${known}` : RESOURCES[kind].add) : kind === "secrets" ? `Replace ${known}` : kind === "variables" ? `Change ${known}` : `Sign in to ${known}`;
  const [verb, doing] = kind === "registries" ? ["Sign in", "Signing in…"] : ["Save", "Saving…"];
  const ready = $derived(machine && name && value && (kind !== "registries" || user));

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !ready) return;
    busy = true;
    problem = undefined;
    try {
      if (kind === "registries") await signIn(machine, { registry: name, user, password: value });
      else await (what === "add" ? addValue : replaceValue)(machine, kind, { name, value });
      done({ kind, machine, name });
    } catch (e) {
      problem = e as Error;
      busy = false;
    }
  }

  const BOX = { autocapitalize: "off", autocomplete: "off", spellcheck: false } as const;
</script>

<Dialog {title} {close} {busy}>
  <form id={form} onsubmit={submit} class="flex flex-col gap-3">
    {#if !at && machines.all.length > 1}
      <Field label="Machine">
        {#snippet children(box)}
          <select {...box} bind:value={() => machine, (id) => (chosen = id)} disabled={busy}>
            {#each online as { id } (id)}<option value={id}>{id}</option>{/each}
          </select>
        {/snippet}
      </Field>
    {/if}
    {#if !known}
      <Field
        label={kind === "registries" ? "Registry" : "Name"}
        hint={{
          secrets: "Letters, digits, _, - and . are allowed.",
          variables: "Letters, digits and _ are allowed, such as DATA_DIR.",
          registries: "Such as ghcr.io, or docker.io for Docker Hub.",
        }[kind]}
      >
        {#snippet children(box)}
          <!-- svelte-ignore a11y_autofocus (that's what it's opened for) -->
          <input {...box} {...BOX} bind:value={typed} autofocus required readonly={busy} />
        {/snippet}
      </Field>
    {/if}
    {#if kind === "registries"}
      <Field label="User name">
        {#snippet children(box)}
          <!-- svelte-ignore a11y_autofocus (the same) -->
          <input {...box} {...BOX} bind:value={user} autofocus={!!known} required readonly={busy} />
        {/snippet}
      </Field>
      <Field label="Password" hint="Many registries want a token here, and not the password of their website.">
        {#snippet children(box)}
          <input {...box} bind:value type="password" autocomplete="new-password" required readonly={busy} />
        {/snippet}
      </Field>
    {:else if kind === "secrets"}
      <Field label={what === "add" ? "Value" : "New value"} hint="It's kept just as it is here, with spaces and line breaks.">
        {#snippet children(box)}
          <!-- svelte-ignore a11y_autofocus (the same) -->
          <textarea
            {...box}
            {...BOX}
            bind:value
            autofocus={!!known}
            required
            readonly={busy}
            rows="3"
            class="mt-1 block max-h-[40dvh] min-h-20 w-full rounded-box border border-line-field bg-surface px-3 py-2 font-mono"
          ></textarea>
        {/snippet}
      </Field>
    {:else}
      <Field label="Value" hint={"Quadlets on this machine get it in place of ${" + (name || "NAME") + "}."}>
        {#snippet children(box)}
          <!-- svelte-ignore a11y_autofocus (the same) -->
          <input {...box} {...BOX} bind:value autofocus={!!known} required readonly={busy} />
        {/snippet}
      </Field>
    {/if}
  </form>
  {#if problem}
    <ProblemNotice title={kind === "registries" ? `Can't sign in to ${name}` : `Can't save ${name}`} {problem} />
  {/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button type="submit" {form} look="main" {busy} disabled={!ready}>{busy ? doing : verb}</Button>
  {/snippet}
</Dialog>
