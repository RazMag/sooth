<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import Field from "../../ui/Field.svelte";

  interface Props {
    machine: Machine | undefined;
    value: string;
  }
  let { machine, value = $bindable() }: Props = $props();
  const list = $props.id();

  const known = $derived(machine?.folder.folders ?? []);
  const isNew = $derived(value.trim() !== "" && !known.includes(value.trim()));
</script>

<Field
  label="Folder"
  hint={isNew ? "This folder is new. It will be created." : "Leave it empty for no folder."}
>
  {#snippet children(box)}
    <input {...box} bind:value list={list} autocapitalize="off" autocomplete="off" spellcheck="false" />
    <datalist id={list}>
      {#each known as folder}<option value={folder}></option>{/each}
    </datalist>
  {/snippet}
</Field>
