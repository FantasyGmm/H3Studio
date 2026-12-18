// Set the palette before loading the stylesheet so a saved theme paints immediately.
(() => {
  const key = 'h3.theme';
  const root = document.documentElement;
  const system = matchMedia('(prefers-color-scheme: dark)');
  let choice, button;
  try { choice = localStorage.getItem(key) } catch {}

  function render() {
    const dark = choice === 'dark' || (choice !== 'light' && system.matches);
    root.dataset.theme = dark ? 'dark' : 'light';
    if (button) {
      button.title = dark ? '切换到亮色主题' : '切换到暗色主题';
      button.setAttribute('aria-label', button.title);
    }
  }
  render();
  system.addEventListener('change', render);
  document.addEventListener('DOMContentLoaded', () => {
    button = document.getElementById('theme');
    render();
    button.addEventListener('click', () => {
      choice = root.dataset.theme === 'dark' ? 'light' : 'dark';
      render();
      try { localStorage.setItem(key, choice) } catch {}
    });
  });
})();
