<script lang="ts">
  import { checkUpdates, setUpdateTimer, updateNow } from "../../api/client.ts";
  import type { Machine } from "../../api/types.ts";
  import { machineHref, unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import type { Known } from "../../state/updates.svelte.ts";
  import { ago, nameOf, plural, type Tone } from "../../status.ts";
  import { schedule, until } from "../../timers.ts";
  import { summary, unwell, waiting } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  interface Props {
    machine: Machine;
    known?: Known;
    old: boolean;
    load: () => Promise<void>;
  }
  let { machine, known, old, load }: Props = $props();

  const updates = $derived(known?.updates);
  const timer = $derived(updates?.timer);
  const on = $derived(timer?.active === "active");
  const wanting = $derived(machine.units.filter(({ autoUpdate }) => autoUpdate));
  const next = $derived(updates ? waiting(machine, updates) : []);
  const bad = $derived(updates ? unwell(machine, updates) : []);
  const back = $derived(bad.filter(({ done }) => done === "rolledBack"));

  const status = $derived.by((): { word: string; tone: Tone } | undefined => {
    if (!updates) return undefined;
    if (updates.running) return { word: "Updating", tone: "ok" };
    if (on) return { word: "On", tone: "ok" };
    // Nobody misses it if nothing waits for it.
    return { word: timer ? "Off" : "Not there", tone: wanting.length > 0 ? "warn" : "quiet" };
  });

  const facts = $derived.by(() => {
    if (!updates) return [];
    const { last } = updates;
    return [
      ...(timer ? [{ label: on ? "Looks for new images" : "Once it's on", value: schedule(timer.waitsFor) }] : []),
      ...(on && timer!.next ? [{ label: "Next time", value: until(timer!.next, clock.now) }] : []),
      {
        label: "Last time",
        value: last ? `${ago(last.at, clock.now)}: ${last.updates.length === 0 && last.problem ? "failed" : summary(last.updates).toLowerCase()}` : "Not yet",
      },
    ].map(({ label, value }) => ({ label, value: value.charAt(0).toUpperCase() + value.slice(1) }));
  });

  let busy = $state<"timer" | "check">();
  let asking = $state(false);
  let problem = $state.raw<{ title: string; error: Error }>();

  async function run(what: NonNullable<typeof busy>, title: string, work: () => Promise<unknown>) {
    if (busy) return;
    [busy, problem] = [what, undefined];
    try {
      await work();
    } catch (e) {
      problem = { title, error: e as Error };
    }
    await load();
    busy = undefined;
  }

  const turn = (to: boolean) => run("timer", `Couldn't turn it ${to ? "on" : "off"}`, () => setUpdateTimer(machine.id, to));
  const check = () => run("check", "Couldn't check", () => checkUpdates(machine.id));
  async function update() {
    await updateNow(machine.id);
    await load();
  }
</script>

{#snippet links(files: (string | null)[], services: string[])}
  {#each files as file, i (i)}{#if i > 0}{", "}{/if}{#if file}<a
        href={unitHref({ machine: machine.id, file })}
        class="font-medium wrap-anywhere hover:underline">{nameOf(file)}</a
      >{:else}{services[i]}{/if}{/each}
{/snippet}

<li class="flex flex-col gap-4 rounded-box border border-line-strong bg-surface p-5">
  <div class="flex items-center justify-between gap-3">
    <h2 class="min-w-0 truncate" title={machine.id}>
      <a href={machineHref(machine.id)} class="hover:underline">{machine.id}</a>
    </h2>
    {#if status}<Status {...status} {old} />{/if}
  </div>

  {#if !updates}
    {#if known?.failed && !old}
      <LoadProblem title="Can't show the updates" problem={known.failed} again={() => void load()} />
    {:else}
      <p class="text-muted">
        {machine.link.state === "connecting" ? "Connecting…" : old ? `Sooth can't reach ${machine.id}, so it can't show its updates.` : "Loading…"}
      </p>
    {/if}
  {:else}
    {#if !timer}
      <p>Podman came without its timer for updates here (<span class="font-mono wrap-anywhere">podman-auto-update.timer</span>).</p>
    {:else if !on}
      <p>
        {#if wanting.length > 3}
          Automatic updates are off on this machine, so {wanting.length} containers don't get any, though their quadlets ask for them.
        {:else if wanting.length > 0}
          Automatic updates are off on this machine, so {@render links(wanting.map(({ file }) => file), [])}
          {wanting.length === 1 ? "doesn't get any, though its quadlet asks" : "don't get any, though their quadlets ask"} for them.
        {:else}
          Automatic updates are off on this machine.
        {/if}
      </p>
    {:else if !timer.startsAtBoot}
      <p>It's on only until {machine.id} restarts, because it isn't enabled.</p>
    {/if}
    <Facts {facts} />

    {#if back.length > 0}
      <Notice tone="warn" title="{plural(back.length, "container")} went back to the old image">
        <p>
          The new image of {@render links(back.map(({ unit }) => unit.file), [])} didn't start. Podman tries it again each
          time, and the container is down meanwhile. Until there is a better one, you can turn its updates off below.
        </p>
      </Notice>
    {/if}
    {#if updates.last?.problem}
      <Notice tone="warn" title="Not everything worked the last time"><ErrorText text={updates.last.problem} /></Notice>
    {/if}
    {#if updates.logProblem}
      <Notice tone="warn" title="Can't read what podman did the last time"><ErrorText text={updates.logProblem} /></Notice>
    {/if}
    {#if updates.problem && updates.problem !== updates.last?.problem}
      <Notice tone="warn" title="Can't look for all new images"><ErrorText text={updates.problem} /></Notice>
    {/if}

    <p role="status">
      {#if updates.running}
        Podman is updating containers now. That can take some minutes.
      {:else if updates.checking && updates.checked === null}
        Looking for new images…
      {:else if next.length > 0}
        {plural(next.length, "new image")}: {@render links(next.map(({ file }) => file), next.map(({ service }) => service))}
      {:else if wanting.length > 0 && !updates.problem && updates.checked !== null}
        No new images, as of {ago(updates.checked, clock.now)}.
      {/if}
    </p>

    {#if problem}<ProblemNotice title={problem.title} problem={problem.error} />{/if}
    <div class="flex flex-wrap gap-2">
      {#if timer && !(on && timer.startsAtBoot)}
        <Button look="main" disabled={old} busy={busy === "timer"} onclick={() => turn(true)}>
          {busy === "timer" ? "Turning on…" : on ? "Keep it on" : "Turn on"}<span class="sr-only"> updates on {machine.id}</span>
        </Button>
      {/if}
      {#if timer}
        <Button disabled={old || updates.running || wanting.length + next.length === 0} onclick={() => (asking = true)}>
          Update now<span class="sr-only"> on {machine.id}</span>
        </Button>
      {/if}
      <Button disabled={old || updates.running} busy={busy === "check" || updates.checking} onclick={check}>
        {busy === "check" || updates.checking ? "Checking…" : "Check again"}<span class="sr-only"> on {machine.id}</span>
      </Button>
      {#if on}
        <Button disabled={old} busy={busy === "timer"} onclick={() => turn(false)}>
          {busy === "timer" ? "Turning off…" : "Turn off"}<span class="sr-only"> updates on {machine.id}</span>
        </Button>
      {/if}
    </div>
  {/if}
</li>

{#if asking}
  <ConfirmDialog
    title="containers on {machine.id}"
    words={{ title: "Update", button: "Update now", doing: "Starting…" }}
    look="main"
    act={update}
    close={() => (asking = false)}
  >
    {#if next.length > 0}
      <p>Podman downloads {plural(next.length, "new image")} and restarts {@render links(next.map(({ file }) => file), next.map(({ service }) => service))}.</p>
    {:else}
      <p>There was nothing new when Sooth last asked. Podman looks again, and restarts what has a new image.</p>
    {/if}
    <p class="text-label text-muted">If a new image doesn't start, podman goes back to the old one. It also removes old images that have no name and that nothing uses.</p>
  </ConfirmDialog>
{/if}
