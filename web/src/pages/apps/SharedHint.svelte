<script lang="ts">
  import { lookInGit } from "../../api/client.ts";
  import { alsoFor, type Done } from "./shared.ts";

  interface Props {
    machine: string;
    /** Of a file in a folder from git. */
    path: string;
    /** What happens to it. */
    done: Done;
    /** Machines that the page says it of already. */
    without?: string[];
    /** What else there is to know, if there are any. */
    more?: string;
  }
  let { machine, path, done, without = [], more }: Props = $props();
  const found = $derived(lookInGit(machine, path, done === "deleted" || done === "moved"));
</script>

<!-- Which other machines a change to this file is for. -->
{#await found then { reached, shared }}
  {const words = $derived(alsoFor(shared.filter((one) => !without.includes(one.machine)), machine, done))}
  {#if words}
    <p class="font-medium">{words}{more ? ` ${more}` : ""}</p>
  {:else if !reached}
    <p>If other machines get this file from the same repository, it's {done} there too.</p>
  {/if}
{:catch}
  <p>If other machines get this file from the same repository, it's {done} there too.</p>
{/await}
