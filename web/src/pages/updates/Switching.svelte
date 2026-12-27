<script lang="ts">
  import { untrack } from "svelte";
  import { Problem } from "../../api/client.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { type Progress, switching } from "../../state/switching.svelte.ts";
  import { nameOf, type Tone } from "../../status.ts";
  import { STEPS } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";
  import Status from "../../ui/Status.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  /** Which machines have something new to say. */
  let { over }: { over: (machines: string[]) => void } = $props();

  const settled = $derived(
    switching.batches.flatMap(({ id, all }) => [...all.values()].filter(({ step, problem }) => step === "done" || problem).map(({ machine, file }) => `${machine} ${file} ${id}`)),
  );
  $effect(() => {
    const machines = [...new Set(settled.map((one) => one.split(" ")[0]!))];
    if (machines.length > 0) untrack(() => over(machines));
  });

  /** What is true now, whatever went wrong. */
  function title({ step, problem }: Progress): string {
    if (step === "restarting") return "The tag is changed, but it isn't well";
    if (problem instanceof Problem && problem.code === "notReloaded") return "The tag is changed, but nothing was restarted";
    return "Nothing was changed";
  }

  function status({ step, problem }: Progress, isOver: boolean): { word: string; tone: Tone } {
    if (problem) return { word: step === "restarting" ? "Failed" : "Not switched", tone: "bad" };
    if (step === "done") return { word: STEPS.done, tone: "ok" };
    if (isOver) return { word: "Unknown", tone: "quiet" };
    return { word: step ? `${STEPS[step]}…` : "Waiting", tone: "quiet" };
  }
</script>

{#each switching.batches as { id, title: what, all, over: isOver, problem } (id)}
  <section class="mt-4 mb-8 rounded-box border border-line-strong bg-surface p-5" aria-labelledby="switch-{id}">
    <div class="flex items-center justify-between gap-3">
      <h2 id="switch-{id}" class="min-w-0 wrap-anywhere">{isOver ? "Switch" : "Switching"} to {what}</h2>
      {#if isOver}
        <Button onclick={() => switching.dismiss(id)}>Dismiss<span class="sr-only"> the switch to {what}</span></Button>
      {/if}
    </div>
    <ul class="mt-3 flex flex-col gap-3" role="status">
      {#each all.values() as one (`${one.machine}/${one.file}`)}
        <li>
          <div class="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-1">
            <p>
              <a href={unitHref(one)} class="font-medium wrap-anywhere hover:underline">{nameOf(one.file)}</a>
              <span class="text-label text-muted">on {one.machine}</span>
            </p>
            <Status {...status(one, isOver)} />
          </div>
          {#if one.problem}
            <div class="mt-2">
              <ProblemNotice title={title(one)} problem={one.problem} />
              {#if one.step === "restarting"}
                <p class="mt-1 max-w-150 text-label text-muted">
                  Its log may say why. You can put the old tag back in its quadlet, but only if the app can still read its data.
                </p>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
    {#if problem}<div class="mt-3"><ProblemNotice title="Can't tell how it goes on" {problem} /></div>{/if}
  </section>
{/each}
