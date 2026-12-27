<script lang="ts">
  let { text }: { text: string } = $props();
</script>

<!-- One press selects all of it. Copying by a button works only with https. -->
<code class="block rounded-inner border border-line bg-raised px-3 py-2 font-mono text-label text-ink select-all wrap-anywhere">{text}</code>
