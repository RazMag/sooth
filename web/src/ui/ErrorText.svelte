<script lang="ts">
  let { text }: { text: string } = $props();
</script>

<!-- Just as it came, so that it can be told from our own words and searched for. -->
<p class="font-mono text-label wrap-anywhere whitespace-pre-wrap">{text}</p>
