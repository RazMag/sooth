<script lang="ts">
  import Field from "../../ui/Field.svelte";

  let { value = $bindable(), hint }: { value: string; hint?: string } = $props();
</script>

<!-- What a commit is called. -->
<Field label="Message for the commit" {hint}>
  {#snippet children(box)}
    <input {...box} bind:value required autocomplete="off" />
  {/snippet}
</Field>
