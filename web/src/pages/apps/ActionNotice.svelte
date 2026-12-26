<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import { filters } from "./filters.svelte.ts";

  interface Props {
    address: UnitAddress;
    /** Whether to offer the logs, and with the panel as a page. */
    logs?: { full: boolean };
  }
  let { address, logs }: Props = $props();

  const failure = $derived(actions.failure(address));
  const code = $derived(failure?.problem instanceof Problem ? failure.problem.code : undefined);
</script>

{#if failure}
  <div role="alert">
    {const { action, problem } = $derived(failure)}
    {const name = $derived(nameOf(address.file))}
    <Notice
      tone="bad"
      title={code === "unitFailed" ? `${name} didn't ${action}` : `Can't ${action} ${name}`}
    >
      {#if code === "noAnswer"}
        <!-- Our own words: there was nobody to say it. -->
        <p>{problem.message}</p>
      {:else}
        <ErrorText text={problem.message} />
      {/if}
      <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
        <Button onclick={() => actions.dismiss(address)}>Dismiss</Button>
        {#if code === "unitFailed" && logs}
          <a
            href={filters.unit(address, { tab: "logs", full: logs.full })}
            class="flex min-h-11 items-center font-medium text-accent hover:underline mid:min-h-0"
          >
            See why in the logs
          </a>
        {/if}
      </div>
    </Notice>
  </div>
{/if}
