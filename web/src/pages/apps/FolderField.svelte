<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import Combobox from "../../ui/Combobox.svelte";
  import Field from "../../ui/Field.svelte";

  interface Props {
    machine: Machine | undefined;
    value: string;
  }
  let { machine, value = $bindable() }: Props = $props();

  const known = $derived(machine?.folder.folders ?? []);
  const isNew = $derived(value.trim() !== "" && !known.includes(value.trim()));
</script>

<Field
  label="Folder"
  hint={isNew ? "This folder is new. It will be created." : "Leave it empty for no folder."}
>
  {#snippet children(box)}
    <Combobox {...box} bind:value options={known} what="folders" autocapitalize="off" spellcheck="false" />
  {/snippet}
</Field>
