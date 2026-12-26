<script lang="ts">
  import Combobox from "../../ui/Combobox.svelte";
  import Field from "../../ui/Field.svelte";

  interface Props {
    /** Those that can be chosen. */
    folders: string[];
    value: string;
  }
  let { folders, value = $bindable() }: Props = $props();

  const isNew = $derived(value.trim() !== "" && !folders.includes(value.trim()));
</script>

<Field
  label="Folder"
  hint={isNew ? "This folder is new. It will be created." : "Leave it empty for no folder."}
>
  {#snippet children(box)}
    <Combobox {...box} bind:value options={folders} what="folders" autocapitalize="off" spellcheck="false" />
  {/snippet}
</Field>
