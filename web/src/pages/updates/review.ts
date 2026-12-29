import { suggestUpdates } from "../../api/client.ts";
import type { WantedUpdates } from "../../api/types.ts";
import { router, type UnitAddress, unitHref } from "../../router.svelte.ts";
import { edit } from "../../state/edit.svelte.ts";
import { nameOf } from "../../status.ts";

/** Opens the quadlet with another tag, or with updates turned on or off, for review like any
 *  other edit. It can be the `.image` that has the tag. */
export async function review({ machine, file }: UnitAddress, wanted: WantedUpdates, href = unitHref) {
  const suggestion = await suggestUpdates(machine, file, wanted);
  const unit = { machine, file: suggestion.file };
  // Podman looks at both only when it makes the container.
  const name = nameOf(unit.file);
  const message = wanted.tag
    ? `Switch ${name} to ${wanted.tag}`
    : `${wanted.auto ? "Let" : "Don't let"} podman update ${name} by itself`;
  edit.suggest(unit, suggestion, { harmless: false, message });
  router.go(href(unit));
}
