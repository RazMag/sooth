<script lang="ts">
  import type { UnitState } from "../../api/types.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { allowed, DOING, whyNot } from "../../status.ts";
  import Button from "../../ui/Button.svelte";

  interface Props {
    address: UnitAddress;
    state: UnitState | null;
    /** Why the machine can't be asked, if it can't. */
    away?: string;
  }
  let { address, state, away }: Props = $props();

  const can = $derived(away ? [] : allowed(state));
  const running = $derived(actions.running(address));
  const main = $derived(
    running && running !== "stop"
      ? running
      : can.includes("start") || !state || state.active === "inactive"
        ? "start"
        : "restart",
  );
  const why = $derived(away ?? whyNot(state));
</script>

<!-- Always both, so that nothing moves away from under the mouse. -->
<div class="flex flex-wrap items-center gap-x-4 gap-y-2">
  <div class="flex gap-2">
    <Button
      onclick={() => actions.run(address, main)}
      busy={running === main}
      disabled={running !== main && !can.includes(main)}
    >
      {running === main ? DOING[main] : main === "start" ? "Start" : "Restart"}
    </Button>
    <Button
      onclick={() => actions.run(address, "stop")}
      busy={running === "stop"}
      disabled={running !== "stop" && !can.includes("stop")}
    >
      {running === "stop" ? DOING.stop : "Stop"}
    </Button>
  </div>
  {#if why}
    <p class="text-label text-muted">{why}</p>
  {/if}
</div>
