<script lang="ts">
  let { path }: { path: string } = $props();
</script>

<!-- A long one is broken after a / where that helps. -->
<span class="font-mono wrap-anywhere">{#each path.split(/(?<=\/)/) as part}{part}<wbr />{/each}</span>
