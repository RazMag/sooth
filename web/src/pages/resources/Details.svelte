<script lang="ts">
  import X from "@lucide/svelte/icons/x";
  import { removeValue, signOut } from "../../api/client.ts";
  import { names, RESOURCES, type Resource, type ResourceKind, setBy } from "../../resources.ts";
  import { router, unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { ago, statusOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Command from "../../ui/Command.svelte";
  import Facts from "../../ui/Facts.svelte";
  import { keepFocus } from "../../ui/focus.ts";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import MachineNotice from "../MachineNotice.svelte";
  import type { Asked } from "./Dialogs.svelte";
  import PortDetails from "./PortDetails.svelte";
  import RestartNotice from "../RestartNotice.svelte";
  import SecretValue from "./SecretValue.svelte";

  interface Props {
    address: { machine: string; name: string };
    kind: ResourceKind;
    /** None if there is nothing at this address. */
    resource: Resource | undefined;
    /** Whether it has just got another value. */
    changed: boolean;
    /** Where one goes from here. */
    close: string;
    ask: (what: Asked) => void;
  }
  let { address, kind, resource, changed, close, ask }: Props = $props();

  const machine = $derived(machines.all.find(({ id }) => id === address.machine));
  const old = $derived(machines.link === "lost" || machine?.link.state !== "online");
  const waiting = $derived(machines.link === "connecting" || (!!machine && !(kind === "ports" ? machine.facts : machine.supplies) && !old));
  const { secret, variable, login, users = [], problem } = $derived(resource ?? ({} as Partial<Resource>));
  const missing = $derived(!!resource && !secret && !variable && !login);
  /** Sooth leaves alone what others have set. */
  const ours = $derived(!variable || variable.ours);

  const facts = $derived([
    { label: "Machine", value: address.machine },
    ...(secret ? [{ label: "Changed", value: ago(Date.parse(secret.changed), clock.now) }] : []),
    ...(variable ? [{ label: "Set by", value: setBy(variable) }] : []),
    ...(login ? [{ label: "User", value: login.user ?? "Not known" }, { label: "After a restart", value: login.saved ? "Kept" : "Lost" }] : []),
  ]);

  let removing = $state(false);
  async function remove() {
    if (kind === "registries") await signOut(address.machine, address.name);
    else if (kind !== "ports") await removeValue(address.machine, kind, address.name);
    router.go(close);
  }
  const add = () => kind !== "ports" && ask({ what: "add", kind, ...address });
  const again = () => kind !== "ports" && ask({ what: "change", kind, ...address, user: login?.user ?? undefined });
</script>

<div class="flex items-start gap-2">
  <!-- Gets the focus when the list is hidden. -->
  <h2 class="min-w-0 flex-1 text-panel tracking-[-0.015em] outline-none wrap-anywhere" tabindex="-1" data-title>
    {resource?.label ? `${resource.label} port` : kind === "ports" ? `Port ${address.name}` : address.name}
  </h2>
  <a
    href={close}
    title="Close"
    aria-label="Close"
    class="hidden size-9.5 items-center justify-center rounded-box text-muted hover:bg-raised hover:text-ink wide:flex"
  >
    <X size={20} aria-hidden="true" />
  </a>
</div>

{#if resource?.opened && machine}
  <div class="mt-2 flex flex-col gap-4">
    <div class="empty:hidden"><MachineNotice {machine} /></div>
    <PortDetails {resource} opened={resource.opened} {old} />
  </div>
{:else if resource && machine}
  <div class="mt-2 flex flex-col gap-4">
    <div class="empty:hidden"><MachineNotice {machine} /></div>
    {#if missing}
      <div {@attach keepFocus}>
        <Notice tone="warn" title="There is no {RESOURCES[kind].one} of this name on {machine.id}">
          <p>
            {names(users)}
            {#if kind === "secrets"}
              {users.length === 1 ? "needs" : "need"} it, and can't start without it.
            {:else}
              {users.length === 1 ? "uses" : "use"} it, and {users.length === 1 ? "gets" : "get"} nothing in its place.
            {/if}
          </p>
          <div class="mt-2">
            <Button look="main" disabled={old} onclick={add}>{RESOURCES[kind].add}</Button>
          </div>
        </Notice>
      </div>
    {/if}
    {#if changed && !missing}
      {const signedIn = $derived(kind === "registries")}
      <RestartNotice machine={machine.id} said={signedIn ? "Signed in." : "Saved."} users={signedIn ? [] : users} {old} />
    {/if}
    {#if login && !login.saved}
      <Notice tone="warn" title="This login is gone after a restart">
        <p>That is what podman login does by itself. Sign in here, and it's kept.</p>
      </Notice>
    {/if}
    <Facts {facts} />
    {#if variable}
      <div>
        <h3 class="text-label font-medium text-muted">Value</h3>
        {#if variable.value === null}
          <p>Systemd hasn't read {variable.file} yet.</p>
        {:else}
          <div class="mt-1"><Command text={variable.value} /></div>
        {/if}
      </div>
    {/if}
    {#if secret}
      <!-- What was shown isn't the value any more once there is another. -->
      {#key secret.changed}<SecretValue machine={machine.id} name={secret.name} {old} />{/key}
    {/if}
    {#if login?.saved && login.session}
      <p class="text-label text-muted">
        Someone has signed in with podman login since. Until the next restart podman uses that login, and then the saved one.
      </p>
    {/if}
    {#if !missing}
      {#if ours}
        <div class="flex flex-wrap items-center gap-2">
          <Button look={problem ? "main" : "normal"} disabled={old} onclick={again}>
            {secret ? "Replace" : variable ? "Change" : login?.saved ? "Change login" : "Sign in again"}
          </Button>
          <Button disabled={old || (kind !== "registries" && users.length > 0)} onclick={() => (removing = true)}>
            {kind === "registries" ? "Sign out" : "Remove"}
          </Button>
          {#if kind !== "registries" && users.length > 0}
            <span class="text-label text-muted">It can be removed once nothing uses it.</span>
          {/if}
        </div>
      {:else}
        <p class="text-label text-muted">Sooth changes only variables it has set itself.</p>
      {/if}
    {/if}
    <section>
      <h3 class="text-label font-medium text-muted">Used by</h3>
      {#if users.length === 0}
        <p>{kind === "registries" ? "No image on this machine is from there." : "No quadlet uses it."}</p>
      {:else}
        <ul class="mt-1 overflow-hidden rounded-box border border-line-strong bg-surface">
          {#each users as unit (unit.file)}
            <li class="border-b border-line last:border-0">
              <a
                href={unitHref({ machine: machine.id, file: unit.file })}
                class="flex min-h-11 items-center justify-between gap-4 px-4 -outline-offset-2 hover:bg-raised mid:min-h-9.5"
              >
                <span class="min-w-0 truncate font-medium" title={unit.file}>{unit.file}</span>
                <Status {...statusOf(unit.state, unit.kind)} {old} />
              </a>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  </div>
{:else if waiting}
  <p class="mt-2 text-muted">Looking…</p>
{:else}
  <p class="mt-2">
    {machine ? `${kind === "ports" ? "No quadlet opens this port" : `There is no ${RESOURCES[kind].one} of this name`} on ${machine.id}.` : `There is no machine called ${address.machine}.`}
  </p>
{/if}

{#if removing}
  <ConfirmDialog
    title={address.name}
    act={remove}
    close={() => (removing = false)}
    words={kind === "registries" ? { title: "Sign out of", button: "Sign out", doing: "Signing out…" } : undefined}
  >
    {#if kind === "registries"}
      <p>Podman can't download private images from there any more. What runs goes on.</p>
    {:else if kind === "secrets"}
      <p>Its value can't be brought back. No quadlet on {address.machine} uses it.</p>
    {:else}
      <p>No quadlet on {address.machine} uses it.</p>
    {/if}
  </ConfirmDialog>
{/if}
