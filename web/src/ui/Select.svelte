<script lang="ts" generics="T extends string">
  interface Props {
    label: string;
    options: { value: T; label: string }[];
    value: T;
    change: (value: T) => void;
  }
  let { label, options, value, change }: Props = $props();
</script>

<select
  aria-label={label}
  bind:value={() => value, change}
  class="h-11 max-w-full rounded-box border border-line-strong bg-surface px-3 font-medium hover:bg-raised mid:h-9.5"
>
  {#each options as option (option.value)}
    <option value={option.value}>{option.label}</option>
  {/each}
</select>
