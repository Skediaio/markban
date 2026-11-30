// Light/dark switch: a per-viewer preference kept in localStorage, never written to the board.
// Loaded in the head without defer so the stored mode applies before the first paint.
(() => {
  const KEY = "markban-theme";
  const MODES = ["system", "light", "dark"];
  const root = document.documentElement;
  const read = () => {
    try {
      const v = localStorage.getItem(KEY);
      return MODES.includes(v) ? v : "system";
    } catch (_) {
      return "system";
    }
  };
  const apply = (mode) => {
    if (mode === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", mode);
    const button = document.querySelector(".theme-toggle");
    if (button) {
      button.setAttribute("data-mode", mode);
      button.setAttribute("aria-label", "Theme: " + mode);
    }
  };
  apply(read());
  // The button only exists once the app has rendered: sync it then.
  new MutationObserver(() => {
    const button = document.querySelector(".theme-toggle");
    if (button && button.getAttribute("data-mode") !== read()) apply(read());
  }).observe(root, { childList: true, subtree: true });
  document.addEventListener("click", (e) => {
    if (!(e.target.closest && e.target.closest(".theme-toggle"))) return;
    const next = MODES[(MODES.indexOf(read()) + 1) % MODES.length];
    try {
      localStorage.setItem(KEY, next);
    } catch (_) {}
    apply(next);
  });
})();
