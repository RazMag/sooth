<script lang="ts">
  import type { Machine, Unit } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { looking } from "../../state/looks.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { allowed, DOING, nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import { keepFocus } from "../../ui/focus.ts";
  import ActionNotice from "../apps/ActionNotice.svelte";
  import FailedNotice from "../FailedNotice.svelte";

  let { machine, unit }: { machine: Machine; unit: Unit } = $props();

  const address = $derived({ machine: machine.id, file: unit.file });
  const look = looking(() => unit, () => machine.id);
  const busy = $derived(actions.running(address) === "restart");
</script>

<!-- It goes away with the button that was pressed. -->
<div {@attach keepFocus}>
  <FailedNotice {address} look={look.now} on={machines.all.length > 1 ? machine.id : undefined} href={unitHref(address, { tab: "logs" })}>
    <Button {busy} disabled={!allowed(unit.state).includes("restart")} onclick={() => actions.run(address, "restart")}>
      {busy ? DOING.restart : "Restart"}<span class="sr-only"> {nameOf(unit.file)} on {machine.id}</span>
    </Button>
  </FailedNotice>
  <div class="mt-2 empty:hidden">{#if !actions.failedItself(address)}<ActionNotice {address} />{/if}</div>
</div>
