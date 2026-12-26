<script lang="ts">
  import { filters } from "./filters.svelte.ts";

  let { machine, files, onclick }: { machine: string; files: string[]; onclick?: () => void } = $props();
</script>

<ul class="flex flex-wrap gap-x-4">
  {#each files as file}
    <li>
      <a
        href={filters.unit({ machine, file })}
        {onclick}
        class="flex min-h-11 items-center font-medium text-accent wrap-anywhere hover:underline mid:min-h-7"
      >
        {file}
      </a>
    </li>
  {/each}
</ul>
