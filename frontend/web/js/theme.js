// Runs before the first paint so the wrong theme never flashes.
(() => {
  const dark = matchMedia('(prefers-color-scheme: dark)');
  window.applyTheme = (choice) => {
    const theme = choice === 'dark' || choice === 'light' ? choice : dark.matches ? 'dark' : 'light';
    document.documentElement.dataset.theme = theme;
    document.querySelector('meta[name=theme-color]').content = theme === 'dark' ? '#17191c' : '#d9dce0';
  };
  let choice = 'auto';
  try { choice = JSON.parse(localStorage.getItem('remcon.settings'))?.theme ?? 'auto'; } catch { /* first run */ }
  window.applyTheme(choice);
  dark.addEventListener('change', () => window.applyTheme(window.themeChoice ?? choice));
})();
