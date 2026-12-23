// Without a choice, the system decides. state/theme.svelte.ts writes it.
try {
  const theme = localStorage.getItem("theme");
  if (theme) document.documentElement.dataset.theme = theme;
} catch {
  // Storage can be forbidden.
}
