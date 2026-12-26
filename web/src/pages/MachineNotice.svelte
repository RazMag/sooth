<script lang="ts">
  import { reconnect } from "../api/client.ts";
  import type { Machine } from "../api/types.ts";
  import { clock } from "../state/clock.svelte.ts";
  import { ago, HELP } from "../status.ts";
  import Button from "../ui/Button.svelte";
  import ErrorText from "../ui/ErrorText.svelte";
  import Notice from "../ui/Notice.svelte";

  let { machine }: { machine: Machine } = $props();

  let busy = $state(false);
  /** What came of the button. If it worked, the whole notice is gone. */
  let outcome = $state("");

  async function retry() {
    busy = true;
    outcome = "";
    try {
      await reconnect(machine.id);
      outcome = "Tried again just now, and it didn't work.";
    } catch (e) {
      outcome = (e as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

{#if machine.link.state === "offline"}
  {const { since, message, problem } = $derived(machine.link)}
  {const help = $derived(HELP[problem])}
  <Notice
    tone="warn"
    title={machine.facts
      ? `${machine.id} is offline. Last seen ${ago(since, clock.now)}`
      : `Can't connect to ${machine.id}`}
  >
    <ErrorText text={message} />
    <p>{help.text}</p>
    {#if help.byHand}
      <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1">
        <Button onclick={retry} {busy} aria-label="Try to connect to {machine.id} again">
          {busy ? "Trying…" : "Try again"}
        </Button>
        <span role="status">{outcome}</span>
      </div>
    {/if}
  </Notice>
{/if}
