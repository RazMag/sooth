<script lang="ts">
  import { enableLinger, reconnect, removeMachine } from "../../api/client.ts";
  import type { Machine } from "../../api/types.ts";
  import { machineHref, router } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { health, linkStatus, running } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Command from "../../ui/Command.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Status from "../../ui/Status.svelte";
  import Tabs from "../../ui/Tabs.svelte";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import MachineNotice from "../MachineNotice.svelte";

  let { machine }: { machine: Machine } = $props();

  const old = $derived(machines.link === "lost" || machine.link.state !== "online");
  const about = $derived([
    { label: "Connection", value: machine.ssh ? `ssh ${machine.ssh}` : "Sooth runs here" },
    ...(machine.facts
      ? [
          { label: "Host name", value: machine.facts.hostname },
          { label: "User", value: machine.facts.user },
          { label: "System", value: machine.facts.system },
          { label: "Systemd", value: machine.facts.systemd ?? "Not found" },
          { label: "SELinux", value: machine.facts.selinux ? "On" : "Off" },
        ]
      : []),
  ]);

  /** Not with the first load, which would be too big. */
  const TABS = {
    defaults: () => import("./DefaultsTab.svelte"),
    backups: () => import("./BackupsTab.svelte"),
    timers: () => import("./TimersTab.svelte"),
    alerts: () => import("./AlertsTab.svelte"),
    syncs: () => import("./SyncsTab.svelte"),
  };
  const tab = $derived((["syncs", "defaults", "backups", "timers", "alerts"] as const).find((tab) => tab === router.query.get("tab")));
  const page = $derived(tab && TABS[tab]());
  const tabs = $derived([
    { label: "Overview", href: machineHref(machine.id), current: !tab },
    { label: "Git syncs", href: machineHref(machine.id, "syncs"), current: tab === "syncs" },
    { label: "Defaults", href: machineHref(machine.id, "defaults"), current: tab === "defaults" },
    { label: "Backups", href: machineHref(machine.id, "backups"), current: tab === "backups" },
    { label: "Timers", href: machineHref(machine.id, "timers"), current: tab === "timers" },
    { label: "Alerts", href: machineHref(machine.id, "alerts"), current: tab === "alerts" },
  ]);

  let removing = $state(false);
  let doing = $state<"look" | "linger">();
  let problem = $state.raw<{ title: string; error: Error; linger: boolean }>();

  async function look() {
    doing = "look";
    problem = undefined;
    try {
      await reconnect(machine.id);
    } catch (e) {
      problem = { title: `Can't check ${machine.id}`, error: e as Error, linger: false };
    }
    doing = undefined;
  }

  async function linger() {
    doing = "linger";
    problem = undefined;
    try {
      await enableLinger(machine.id);
    } catch (e) {
      problem = { title: "Couldn't turn it on", error: e as Error, linger: true };
    }
    doing = undefined;
  }

  async function remove() {
    await removeMachine(machine.id);
    router.go("/machines");
  }
</script>

<div class="flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
  <div class="min-w-0">
    <!-- Gets the focus when the list is hidden. -->
    <h2 class="text-panel tracking-[-0.015em] outline-none wrap-anywhere" tabindex="-1" data-title>{machine.id}</h2>
    <div class="mt-1" role="status"><Status {...linkStatus(machine.link)} old={machines.link === "lost"} /></div>
  </div>
  <div class="flex flex-wrap gap-2">
    {#if !old}
      <Button onclick={look} busy={doing === "look"}>{doing === "look" ? "Checking…" : "Check again"}</Button>
    {/if}
    {#if machine.ssh}<Button onclick={() => (removing = true)}>Remove</Button>{/if}
  </div>
</div>

<div class="mt-4 flex flex-col gap-4">
  <!-- Nothing is known about its files before that. -->
  {#if machine.facts}<Tabs label="About {machine.id}" {tabs} />{/if}
  <MachineNotice {machine} />
  {#if tab && machine.facts}
    {#await page then page}
      {#if page}{#key machine.id}<page.default {machine} {old} />{/key}{/if}
    {:catch}
      <p>Can't load this page. Sooth may have been updated: load it anew.</p>
    {/await}
  {:else}
  <section class="rounded-box border border-line-strong bg-surface p-5" aria-label="About {machine.id}">
    <Facts facts={about} />
    {#if machine.facts}
      <p class="mt-4 flex flex-wrap items-center gap-x-3 border-t border-line pt-3 mid:pt-4">
        {running(machine)}
        <a href="/apps?{new URLSearchParams({ machine: machine.id })}" class="flex min-h-11 items-center font-medium text-accent hover:underline mid:min-h-0">
          Show in Apps
        </a>
      </p>
    {/if}
  </section>

  {#if machine.facts}
    <section class="rounded-box border border-line-strong bg-surface p-5">
      <h3 class="text-heading font-bold">Health</h3>
      <ul class="mt-2">
        {#each health(machine.facts) as { name, ok, word, text, can } (name)}
          <li class="border-b border-line py-3 last:border-0 last:pb-0">
            <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-1">
              <span class="font-medium">{name}</span>
              <Status {word} tone={ok ? "ok" : "warn"} {old} />
            </div>
            {#if text}
              <div class="mt-1 flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
                <p class="max-w-150 text-label text-muted">{text}</p>
                {#if can === "linger" && !old}
                  <Button onclick={linger} busy={doing === "linger"}>
                    {doing === "linger" ? "Turning on…" : "Turn on"}
                  </Button>
                {/if}
              </div>
            {/if}
            {#if can === "linger" && problem?.linger}
              <div class="mt-3 flex flex-col gap-3">
                <ProblemNotice title={problem.title} problem={problem.error} />
                <p>Someone who may use sudo there can turn it on with this. Then check again.</p>
                <Command text="sudo loginctl enable-linger {machine.facts.user}" />
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  {/if}
  {#if problem && !problem.linger}<ProblemNotice title={problem.title} problem={problem.error} />{/if}
</div>

{#if removing}
  <ConfirmDialog title={machine.id} act={remove} close={() => (removing = false)}>
    <p>Sooth forgets this machine. Nothing changes on it: its containers go on, and its quadlets stay.</p>
  </ConfirmDialog>
{/if}
