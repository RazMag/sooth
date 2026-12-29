<script lang="ts">
  import { suggestAtBoot } from "../../api/client.ts";
  import type { AtBoot, Machine, Unit } from "../../api/types.ts";
  import { whyNotRenew } from "../../renew.ts";
  import { router, type UnitAddress } from "../../router.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { renewing } from "../../state/renewing.svelte.ts";
  import { nameOf } from "../../status.ts";
  import Menu from "../../ui/Menu.svelte";
  import { review } from "../updates/review.ts";
  import DeleteDialog from "./DeleteDialog.svelte";
  import { filters } from "./filters.svelte.ts";
  import MoveDialog from "./MoveDialog.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    address: UnitAddress;
    machine: Machine;
    unit: Unit;
    /** Why the machine can't be asked, if it can't. */
    away?: string;
    /** The folder from git that it's in. */
    synced?: string;
    /** Missing if it isn't known, or nothing to decide here. */
    atBoot?: AtBoot;
  }
  let { address, machine, unit, away, synced, atBoot }: Props = $props();

  let open = $state<"move" | "delete">();
  let problem = $state.raw<Error>();
  const editing = $derived(edit.isOf(address));
  const why = $derived(away ?? (editing ? "Finish or cancel your edit first." : undefined));
  const close = () => (open = undefined);
  const name = $derived(nameOf(address.file));

  /** What changes the file is shown as a review first. */
  async function suggest(what: () => Promise<void>) {
    problem = undefined;
    try {
      await what();
    } catch (e) {
      problem = e as Error;
    }
  }

  async function startAtBoot(on: boolean) {
    const suggestion = await suggestAtBoot(address.machine, address.file, on);
    edit.suggest(address, suggestion, { harmless: true, message: `${on ? "Start" : "Don't start"} ${name} at boot` });
    router.go(filters.unit(address));
  }

  const items = () => {
    const never = whyNotRenew(unit);
    const auto = unit.autoUpdate !== null;
    const update = never ?? (renewing.busy(address) ? "It's being updated already." : away);
    const updates = { tag: null, auto: !auto, wait: false };
    return [
      ...(unit.kind === "container" ? [{ label: "Update now", act: () => void renewing.start([address]), why: update }] : []),
      ...(unit.kind === "container" && (auto || !never)
        ? [{ label: `Turn ${auto ? "off" : "on"} automatic updates`, act: () => void suggest(() => review(address, updates, filters.unit.bind(filters))), why }]
        : []),
      ...(atBoot === "yes" ? [{ label: "Don't start at boot", act: () => void suggest(() => startAtBoot(false)), why }] : []),
      ...(atBoot && atBoot !== "yes"
        ? [{ label: "Start at boot", act: () => void suggest(() => startAtBoot(true)), why: atBoot === "withPod" ? "Its pod starts it already." : why }]
        : []),
      { label: "Move", act: () => (open = "move"), why },
      { label: "Delete", act: () => (open = "delete"), why },
    ];
  };
</script>

<Menu label="More for {name}" {items} />
{#if problem}
  <div class="basis-full"><ProblemNotice title="Can't change that" {problem} /></div>
{/if}
{#if open === "move"}
  <MoveDialog what={[{ machine, unit }]} {close} />
{:else if open === "delete"}
  <DeleteDialog {address} {unit} {synced} {close} />
{/if}
