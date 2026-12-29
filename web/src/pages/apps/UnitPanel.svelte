<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import Maximize2 from "@lucide/svelte/icons/maximize-2";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import X from "@lucide/svelte/icons/x";
  import { machineHref, router, unitHref, type UnitAddress } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { looking } from "../../state/looks.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { usage } from "../../state/usage.svelte.ts";
  import { isTrouble, nameOf, unitStatus } from "../../status.ts";
  import { syncedFolder } from "../../syncs.ts";
  import { STARTS } from "../../templates.ts";
  import { bytes, percent, shortPorts, uptime } from "../../usage.ts";
  import { highlight } from "../../highlight.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import Tabs from "../../ui/Tabs.svelte";
  import FailedNotice from "../FailedNotice.svelte";
  import MachineNotice from "../MachineNotice.svelte";
  import ActionNotice from "./ActionNotice.svelte";
  import DropInsTab from "./DropInsTab.svelte";
  import EnvTab from "./EnvTab.svelte";
  import FileActions from "./FileActions.svelte";
  import GeneratedTab from "./GeneratedTab.svelte";
  import { filters } from "./filters.svelte.ts";
  import HistoryTab from "./HistoryTab.svelte";
  import LogsTab from "./LogsTab.svelte";
  import RenewNotice from "./RenewNotice.svelte";
  import QuadletTab from "./QuadletTab.svelte";
  import UnitActions from "./UnitActions.svelte";

  interface Props {
    address: UnitAddress;
    /** Whether it takes the whole page. */
    full: boolean;
  }
  let { address, full }: Props = $props();

  const machine = $derived(machines.all.find((m) => m.id === address.machine));
  const unit = $derived(machine?.units.find((u) => u.file === address.file));
  const synced = $derived(machine && unit && syncedFolder(machine, unit.folder));
  const online = $derived(machine?.link.state === "online");
  const old = $derived(machines.link === "lost" || !online);
  const away = $derived(
    machines.link === "lost"
      ? "There is no connection to sooth."
      : online
        ? undefined
        : `${address.machine} is offline.`,
  );
  /** It may still turn up. */
  const waiting = $derived(
    machines.link === "connecting" || (machine && !machine.facts && machine.link.state === "connecting"),
  );
  const tabs = $derived([
    { id: null, label: "Quadlet" },
    // Only containers can have one.
    ...(unit?.kind === "container" ? [{ id: "env", label: "Env file" }] : []),
    { id: "logs", label: "Logs" },
    { id: "drop-ins", label: unit?.dropIns.length ? `Drop-ins ${unit.dropIns.length}` : "Drop-ins" },
    { id: "generated", label: "Generated" },
    ...(synced !== undefined ? [{ id: "history", label: "History" }] : []),
  ]);
  const tab = $derived(tabs.find(({ id }) => id === router.query.get("tab"))?.id ?? null);
  const up = $derived(!old && !!unit && STARTS.includes(unit.kind) && unit.state?.sub === "running");
  const now = $derived(usage.get(address));
  const look = looking(() => (old ? undefined : unit), () => address.machine);
  /** Why it isn't running, if that's so. */
  const failure = $derived(!old && machine && unit && look.now?.result && isTrouble(machine, unit) ? look.now : undefined);
  const BOOT = { yes: "Yes", no: "No", withPod: "With its pod" };
  /** What a timer starts isn't meant to run all the time. */
  const starts = $derived(!!unit && STARTS.includes(unit.kind) && unit.syncs === null);
  const facts = $derived([
    { label: "Machine", value: address.machine },
    { label: "Folder", value: unit?.folder || "None" },
    ...(unit?.pod ? [{ label: "Pod", value: nameOf(unit.pod) }] : []),
    ...(unit?.image ? [{ label: "Image", value: unit.image }] : []),
    ...(unit?.ports.length ? [{ label: "Ports", value: shortPorts(unit.ports) }] : []),
    ...(starts && !old ? [{ label: "Starts at boot", value: look.now ? BOOT[look.now.atBoot] : "–" }] : []),
    ...(unit?.autoUpdate ? [{ label: "Automatic updates", value: "On" }] : []),
    // Always there while it's up, or everything below would jump.
    ...(up ? [
      { label: "CPU", value: now?.cpu == null ? "–" : percent(now.cpu) },
      { label: "Memory", value: now?.memory == null ? "–" : bytes(now.memory) },
      { label: "Uptime", value: now?.since ? uptime(now.since, clock.now) : "–" },
    ] : []),
  ]);

  const ICON = "flex size-11 items-center justify-center rounded-box text-muted hover:bg-raised hover:text-ink mid:size-9.5";
</script>

<div class="flex min-h-0 flex-1 flex-col px-4 pt-4 pb-24 mid:px-5 mid:pb-5">
  <a
    href={filters.list}
    class={["mb-2 flex min-h-11 items-center gap-1.5 self-start font-medium text-accent mid:min-h-0", !full && "wide:hidden"]}
  >
    <ArrowLeft size={18} aria-hidden="true" /> Apps
  </a>
  <div class="flex items-start gap-2">
    <!-- Gets the focus when the panel hides the list. -->
    <h2 class="min-w-0 flex-1 text-panel tracking-[-0.015em] outline-none wrap-anywhere" tabindex="-1" data-title>
      {nameOf(address.file)}
    </h2>
    <a
      href={filters.unit(address, { tab, full: !full })}
      class={[ICON, "hidden wide:flex"]}
      title={full ? "Show beside the list" : "Show as a page"}
      aria-label={full ? "Show beside the list" : "Show as a page"}
    >
      {#if full}<Minimize2 size={18} aria-hidden="true" />{:else}<Maximize2 size={18} aria-hidden="true" />{/if}
    </a>
    <a href={filters.list} class={[ICON, "hidden wide:flex"]} title="Close" aria-label="Close">
      <X size={20} aria-hidden="true" />
    </a>
  </div>

  {#if machine}
    <!-- Otherwise the list beside it says so. -->
    <div class={["mt-3 empty:hidden", !full && "wide:hidden"]}><MachineNotice {machine} /></div>
  {/if}
  {#if machine && unit}
    <!-- Read out when it changes. -->
    <div class="mt-1" role="status"><Status {...unitStatus(unit)} {old} /></div>
    <div class="mt-3 flex flex-wrap items-start gap-x-2 gap-y-2">
      <div class="min-w-0 flex-1"><UnitActions {address} state={unit.state} {away} /></div>
      <!-- Anew for each, so that no dialog is left from another one. -->
      {#key unitHref(address)}<FileActions {address} {machine} {unit} {away} {synced} atBoot={starts ? look.now?.atBoot : undefined} />{/key}
    </div>
    {#if synced !== undefined || unit.syncs !== null}
      <p class="mt-3">
        {#if unit.syncs !== null}It brings the folder {unit.syncs} up to date.{:else}The folder {synced} comes from git, so changes are commits.{/if}
        <a href={machineHref(address.machine, "syncs")} class="font-medium text-accent hover:underline">Git syncs</a>
      </p>
    {/if}
    <div class="mt-3 empty:hidden">{#if !(failure && actions.failedItself(address))}<ActionNotice {address} logs={tab === "logs" ? undefined : { full }} />{/if}</div>
    <div class="mt-3 empty:hidden"><RenewNotice {address} /></div>
    {#if failure}
      <div class="mt-3 empty:hidden"><FailedNotice {address} look={failure} href={tab === "logs" ? undefined : filters.unit(address, { tab: "logs", full })} /></div>
    {/if}
    {#key unitHref(address)}<div class="mt-4" {@attach usage.watch(address)}><Facts {facts} /></div>{/key}
    <div class="mt-4">
      <Tabs
        label="About {nameOf(address.file)}"
        tabs={tabs.map(({ id, label }) => ({
          label,
          href: filters.unit(address, { tab: id, full }),
          current: tab === id,
        }))}
      />
    </div>
    <!-- Another unit is another file and another log: nothing is kept. -->
    {#key `${address.machine}/${address.file}`}
      <div class="-mx-1 min-h-0 flex-1 px-1 pt-4 mid:overflow-y-auto">
        {#if tab === "logs"}
          <LogsTab machine={address.machine} file={address.file} {online} />
        {:else if tab === "history"}
          <HistoryTab {address} {unit} online={!old} />
        {:else if tab === "generated"}
          <GeneratedTab {address} {unit} online={!old} />
        {:else if tab === "env"}
          <EnvTab {address} {unit} online={!old} {synced} />
        {:else if tab === "drop-ins"}
          <DropInsTab {address} {unit} online={!old} {synced} />
        {:else}
          <QuadletTab {address} {machine} {unit} online={!old} />
        {/if}
      </div>
    {/key}
  {:else if edit.isOf(address) && edit.changed && !waiting}
    <!-- Removed while someone was editing it. -->
    <div class="mt-4 flex min-h-0 flex-1 flex-col gap-4 mid:overflow-y-auto">
      <Notice tone="warn" title="This file is gone">
        <p>It was removed from {address.machine}. This is your text. Copy it if you still need it.</p>
        {#if edit.held}<p role="alert" class="font-bold">Finish or cancel your edit first.</p>{/if}
        <div class="mt-2"><Button onclick={() => edit.close()}>Discard my text</Button></div>
      </Notice>
      <CodeBox name={edit.beside?.path ?? address.file} lines={highlight(edit.text)} />
    </div>
  {:else if waiting}
    <p class="mt-2 text-muted">Connecting…</p>
  {:else if !machine}
    <p class="mt-2">There is no machine called {address.machine}.</p>
  {:else}
    <p class="mt-2">
      {machine.facts ? `There is no ${address.file} on ${machine.id}.` : `What is on ${machine.id} isn't known yet.`}
    </p>
  {/if}
</div>
