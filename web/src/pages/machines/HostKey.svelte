<script lang="ts">
  import type { HostKey } from "../../api/types.ts";
  import Command from "../../ui/Command.svelte";

  let { name, key }: { name: string; key: HostKey } = $props();
</script>

<!-- What to compare before a machine is trusted. -->
<p>Sooth doesn't know this machine's key yet. {name} shows this {key.kind} key:</p>
<p class="font-mono text-label font-medium wrap-anywhere" data-key>{key.fingerprint}</p>
<div>
  <p>Compare it with the machine's own. This shows it there:</p>
  <div class="mt-1"><Command text="ssh-keygen -lf /etc/ssh/ssh_host_{key.kind.toLowerCase()}_key.pub" /></div>
</div>
<p class="text-label text-muted">If they differ, something else is answering in its place.</p>
