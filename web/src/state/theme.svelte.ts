export type Theme = "system" | "light" | "dark";

function read(): Theme {
  const theme = document.documentElement.dataset.theme;
  return theme === "light" || theme === "dark" ? theme : "system";
}

/** Kept in this browser. `public/theme.js` applies it when the page loads. */
class ThemeChoice {
  #current = $state(read());

  get current() {
    return this.#current;
  }

  set current(theme: Theme) {
    this.#current = theme;
    if (theme === "system") delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = theme;
    try {
      if (theme === "system") localStorage.removeItem("theme");
      else localStorage.setItem("theme", theme);
    } catch {
      // Storage can be forbidden. Then it lasts until the page is closed.
    }
  }
}

export const theme = new ThemeChoice();
