<script lang="ts">
  interface Props {
    label: string;
    checked: boolean;
    /** Neither one nor the other: some of several. */
    some?: boolean;
    disabled?: boolean;
    change: (checked: boolean) => void;
  }
  let { label, checked, some = false, disabled = false, change }: Props = $props();
</script>

<!-- The label is larger than the box, so that a finger finds it. -->
<label class={["flex h-full min-h-11 w-11 items-center justify-center", !disabled && "cursor-pointer"]}>
  <input
    type="checkbox"
    aria-label={label}
    {disabled}
    bind:checked={() => checked, change}
    indeterminate={some && !checked}
    class="size-4 cursor-[inherit] accent-accent-fill disabled:opacity-60"
  />
</label>
