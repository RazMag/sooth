<script lang="ts">
  import { followLog } from "../../api/logs.ts";
  import { append, runs, type Line } from "../../log.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";

  interface Props {
    machine: string;
    file: string;
    /** Whether the machine can be asked. */
    online: boolean;
  }
  let { machine, file, online }: Props = $props();

  let lines = $state.raw<Line[]>([]);
  let failed = $state<string>();
  let attempt = $state(0);
  /** Nothing came for a moment, so there probably is nothing. */
  let empty = $state(false);
  let latestOnly = $state(true);
  let box = $state<HTMLElement>();
  let height = $state(0);
  /** Whether the end is in view. Then it stays there as lines are added. */
  let atEnd = $state(true);

  const all = $derived(runs(lines));
  const shown = $derived(latestOnly ? all.slice(-1) : all);

  $effect(() => {
    void attempt;
    if (!online) return;
    let wait: ReturnType<typeof setTimeout> | undefined;
    let again = true;
    const close = followLog(machine, file, {
      begin() {
        // What is there stays until there is something to replace it with.
        again = true;
        failed = undefined;
        clearTimeout(wait);
        wait = setTimeout(() => (empty = true), 1_000);
      },
      lines(more) {
        lines = append(again ? [] : lines, more);
        again = false;
      },
      failed: (message) => (failed = message),
    });
    return () => {
      close();
      clearTimeout(wait);
    };
  });

  $effect(() => {
    void shown;
    // A notice above it makes it smaller.
    void height;
    if (atEnd) toEnd();
  });

  function toEnd() {
    if (box) box.scrollTop = box.scrollHeight;
  }

  function scrolled() {
    if (box) atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
  }

  const time = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });
  const day = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
  const began = (at: number) => `${day.format(at)}, ${time.format(at)}`;
</script>

<div class="flex flex-col gap-3 mid:h-full">
  <div class="flex min-h-11 items-center justify-between gap-4 mid:min-h-9.5">
    <label class="flex min-h-11 items-center gap-2 mid:min-h-0">
      <input type="checkbox" class="size-4 accent-accent-fill" bind:checked={latestOnly} />
      Latest run only
    </label>
    {#if !atEnd}
      <Button onclick={toEnd}>Jump to the end</Button>
    {/if}
  </div>
  {#if !online}
    <p class="text-muted">The logs are on the machine, and it can't be reached right now.</p>
  {:else if failed}
    <Notice tone="bad" title="Can't follow the logs">
      <ErrorText text={failed} />
      <div class="mt-2"><Button onclick={() => attempt++}>Try again</Button></div>
    </Notice>
  {/if}
  {#if lines.length > 0}
    <!-- Not a live region: it would read out every line. It can be focused, to
         scroll it with the keyboard. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div
      bind:this={box}
      bind:clientHeight={height}
      onscroll={scrolled}
      role="region"
      aria-label="Logs"
      tabindex="0"
      class="h-[60dvh] overflow-y-auto rounded-box border border-line-strong bg-surface py-2 font-mono text-label leading-6 mid:h-auto mid:min-h-0 mid:flex-1"
    >
      {#each shown as run, i (run.key)}
        {const old = $derived(i < shown.length - 1)}
        {#if shown.length > 1}
          <p class={["bg-raised px-4 font-sans text-muted", i > 0 && "mt-2 border-t border-line-strong"]}>
            {old ? "Earlier run" : "Latest run"}, from {began(run.lines[0]!.time)}
          </p>
        {/if}
        {#each run.lines as line (line.id)}
          <div class={["flex gap-4 px-4", (old || line.program === "systemd") && "text-muted"]}>
            <time class="shrink-0 text-muted" title={began(line.time)}>{time.format(line.time)}</time>
            <span class="min-w-0 whitespace-pre-wrap wrap-anywhere">{line.message}</span>
          </div>
        {/each}
      {/each}
    </div>
  {:else if online && empty && !failed}
    <p class="text-muted">Nothing has been logged yet. New lines show up here.</p>
  {/if}
</div>
