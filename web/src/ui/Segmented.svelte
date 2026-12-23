<script lang="ts" generics="T extends string">
  interface Props {
    label: string;
    options: { value: T; label: string }[];
    value: T;
  }
  let { label, options, value = $bindable() }: Props = $props();
  const name = $props.id();
</script>

<!-- Radio buttons, so arrow keys and screen readers work by themselves. -->
<fieldset class="inline-flex rounded-box border border-line-strong bg-raised p-0.75">
  <legend class="sr-only">{label}</legend>
  {#each options as option (option.value)}
    <label
      class="flex h-9.5 cursor-pointer items-center rounded-inner border border-transparent px-4 font-medium text-muted has-checked:border-line-strong has-checked:bg-surface has-checked:text-ink has-focus-visible:outline-2 has-focus-visible:outline-accent mid:h-8"
    >
      <input type="radio" class="sr-only" {name} value={option.value} bind:group={value} />
      {option.label}
    </label>
  {/each}
</fieldset>
