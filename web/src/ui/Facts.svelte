<script lang="ts">
  let { facts }: { facts: { label: string; value: string }[] } = $props();
</script>

<dl class="flex flex-wrap gap-x-8 gap-y-3">
  {#each facts as { label, value } (label)}
    <div class="min-w-0">
      <dt class="text-label text-muted">{label}</dt>
      <dd class="font-medium wrap-anywhere">{value}</dd>
    </div>
  {/each}
</dl>
