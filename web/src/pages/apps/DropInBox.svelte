<script lang="ts">
  import type { FileText } from "../../api/types.ts";
  import { highlight, link } from "../../highlight.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";

  interface Props {
    one: FileText & { path: string };
    /** Where the quadlets it may name are shown. */
    quadlets: Map<string, string>;
    /** Whether it can be changed now. */
    free: boolean;
    begin: () => void;
    remove: () => void;
  }
  let { one, quadlets, free, begin, remove }: Props = $props();
</script>

{#if one.problems.length > 0}
  <Notice tone="bad" title="Podman can't read this file">
    <Complaints all={one.problems} />
    <p class="mt-1">Until this is fixed, podman ignores it.</p>
  </Notice>
{/if}
<CodeBox name={one.path} lines={link(highlight(one.text), quadlets)} wrong={one.problems.map((p) => p.line)}>
  {#snippet action()}
    <div class="flex gap-2">
      <Button onclick={begin} disabled={!free} aria-label="Edit {one.path}">Edit</Button>
      <Button onclick={remove} disabled={!free} aria-label="Remove {one.path}">Remove</Button>
    </div>
  {/snippet}
</CodeBox>
