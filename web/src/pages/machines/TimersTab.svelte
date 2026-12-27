<script lang="ts">
  import { machineTimers } from "../../api/client.ts";
  import type { Machine, Timer } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { ago } from "../../status.ts";
  import { inTurn, schedule, timerStatus, until } from "../../timers.ts";
  import Facts from "../../ui/Facts.svelte";
  import Status from "../../ui/Status.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";

  let { machine, old }: { machine: Machine; old: boolean } = $props();

  let timers = $state.raw<Timer[]>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);

  // Nothing says when one has run, so it asks again as often as the times on the page move on.
  $effect(() => {
    void [attempt, clock.now];
    if (old || document.hidden) return;
    let current = true;
    machineTimers(machine.id).then(
      (now) => {
        if (current) [timers, failed] = [inTurn(now), undefined];
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  const quadlet = ({ starts }: Timer) => machine.units.find(({ service }) => service === starts);
  const exact = (time: number) =>
    new Date(time).toLocaleString("en-GB", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

  /** After a week `ago` is a date by itself. */
  const past = (time: number) => (clock.now - time < 7 * 86_400_000 ? `${ago(time, clock.now)} (${exact(time)})` : exact(time));

  function facts(timer: Timer) {
    const { last, next, active, waitsFor } = timer;
    const running = timerStatus(timer).word === "Running";
    const planned = next ? `${until(next, clock.now)} (${exact(next)})` : active !== "active" ? "Not while it's off" : running ? "Known when it's done" : "Nothing planned";
    return [
      { label: "Last run", value: last ? past(last) : "Not yet" },
      { label: "Next run", value: planned.charAt(0).toUpperCase() + planned.slice(1) },
      { label: "Schedule", value: schedule(waitsFor) || "None" },
    ];
  }
</script>

<div class="flex flex-col gap-6">
  <div class="max-w-150">
    <p>What {machine.id} starts by the clock, such as backups.</p>
    <p class="mt-1 text-label text-muted">Schedules are in the machine's own time, and dates in yours.</p>
    {#if machine.facts && !machine.facts.linger}
      <p class="mt-1 text-label text-muted">
        Only while the user {machine.facts.user} is logged in there: "Runs without a login" is off, under Overview.
      </p>
    {/if}
  </div>

  {#if failed && !old}
    <LoadProblem title="Can't show the timers" problem={failed} again={() => attempt++} />
  {:else if !timers}
    <p class="max-w-150 text-muted">{old ? `Sooth can't reach ${machine.id}, so it can't show its timers.` : "Loading…"}</p>
  {:else if timers.length === 0}
    <p class="text-muted">There are none so far.</p>
  {:else}
    <ul class="rounded-box border border-line-strong bg-surface px-5">
      {#each timers as timer (timer.name)}
        {const { name, description, starts, run, active, startsAtBoot } = $derived(timer)}
        {const unit = $derived(quadlet(timer))}
        {const status = $derived(timerStatus(timer))}
        <li class={["border-b border-line py-4 last:border-0", old && "text-muted"]}>
          <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-1">
            <h3 class="font-bold wrap-anywhere">{name.replace(/\.timer$/, "")}</h3>
            <Status {...status} {old} />
          </div>
          <p class="text-label text-muted wrap-anywhere">
            {#if description && description !== name}{description}.{/if}
            Starts
            {#if unit}
              <a href={unitHref({ machine: machine.id, file: unit.file })} class="font-medium text-accent hover:underline">{unit.file}</a>
            {:else}
              {starts}
            {/if}
          </p>
          <div class="mt-3"><Facts facts={facts(timer)} /></div>
          {#if status.word === "Failed" && run && run.result !== "success"}
            <p class="mt-3">Systemd says about the last run: {run.result}</p>
          {/if}
          {#if active === "active" && !startsAtBoot}
            <p class="mt-3 text-label text-muted">It's on only until {machine.id} restarts, because it isn't enabled.</p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>
