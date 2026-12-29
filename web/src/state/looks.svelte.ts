import { lookAt } from "../api/client.ts";
import type { Unit, UnitLook } from "../api/types.ts";

/** What systemd says about the unit that is shown, asked again when it changes. Nothing
 *  while there is no unit to ask about. */
export function looking(unit: () => Unit | undefined, machine: () => string): { readonly now?: UnitLook } {
  let found = $state.raw<{ of: string; look: UnitLook }>();
  const key = $derived(`${machine()}/${unit()?.file}`);
  $effect(() => {
    const [asked, of, file] = [unit(), key, unit()?.file];
    if (!asked || !file) return;
    let current = true;
    lookAt(machine(), file).then(
      (look) => {
        if (current) found = { of, look };
      },
      // It's only something more to know. If the machine is gone the page says so.
      () => {},
    );
    return () => (current = false);
  });
  return {
    get now() {
      return found?.of === key ? found.look : undefined;
    },
  };
}
