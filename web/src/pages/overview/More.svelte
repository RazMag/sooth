<script lang="ts">
  import { machines } from "../../state/machines.svelte.ts";
  import Activity from "./Activity.svelte";
  import UpdatesSummary from "./UpdatesSummary.svelte";

  const online = $derived(machines.link === "lost" ? [] : machines.all.filter(({ link }) => link.state === "online"));
</script>

<div class="mt-6 grid grid-cols-1 items-start gap-6 wide:grid-cols-[2fr_1fr]">
  <Activity {online} />
  <UpdatesSummary {online} />
</div>
