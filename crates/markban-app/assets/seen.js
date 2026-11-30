// "Changed since you last looked": per-browser state in localStorage, never written to the board.
// The page root carries data-revs, a fingerprint of every active card's file, and each rendered
// card button its own data-rev. A card whose rev differs from the one stored gets the class `changed`; it counts as seen only once its dialog
// is opened. Without storage the page works, the state then lives until the tab closes.
(() => {
  const KEY = "markban-seen:" + location.pathname;
  const root = document.documentElement;
  let seen = null; // { id: rev }, loaded on the first scan of a rendered board
  let known = null; // the revs of the cards currently on the board
  let queued = false;

  const load = () => {
    try {
      const raw = localStorage.getItem(KEY);
      if (raw === null) return null;
      const value = JSON.parse(raw);
      return value && typeof value === "object" && !Array.isArray(value) ? value : null;
    } catch (_) {
      return null;
    }
  };
  const save = () => {
    try {
      localStorage.setItem(KEY, JSON.stringify(seen));
    } catch (_) {
      // No storage: keep the state in memory.
    }
  };

  // The revs of every active card come from `data-revs` on the page root, whether or not the
  // card is rendered (cells show a preview, collapsed lanes show none). The DOM only gets the dots.
  const readKnown = () => {
    const holder = document.querySelector("[data-revs]");
    if (!holder) return null;
    try {
      const value = JSON.parse(holder.getAttribute("data-revs"));
      return value && typeof value === "object" && !Array.isArray(value) ? value : null;
    } catch (_) {
      return null;
    }
  };

  const scan = () => {
    queued = false;
    const current = readKnown();
    if (!current) return;
    known = current;
    if (seen === null) {
      seen = load();
      if (seen === null) {
        // First visit: everything on the board counts as seen.
        seen = Object.assign({}, known);
        save();
      }
    }
    let dirty = false;
    // An open dialog marks its card seen, also when the card changes while it is open.
    const modal = document.querySelector(".modal[data-card]");
    const open = modal && modal.dataset.card;
    if (open && known[open] !== undefined && seen[open] !== known[open]) {
      seen[open] = known[open];
      dirty = true;
    }
    // Forget cards that left the board.
    for (const id of Object.keys(seen)) {
      if (!(id in known)) {
        delete seen[id];
        dirty = true;
      }
    }
    if (dirty) save();

    const changed = Object.keys(known).filter((id) => seen[id] !== known[id]).length;
    document.querySelectorAll(".card[data-id][data-rev]").forEach((el) => {
      const is = seen[el.dataset.id] !== el.dataset.rev;
      if (el.classList.contains("changed") !== is) el.classList.toggle("changed", is);
    });
    if (changed === 0) root.classList.remove("seen-only");
    const filter = document.querySelector(".seen-filter");
    const all = document.querySelector(".seen-all");
    const count = document.querySelector(".seen-count");
    if (filter) {
      filter.hidden = changed === 0;
      filter.setAttribute("aria-pressed", String(root.classList.contains("seen-only")));
    }
    if (all) all.hidden = changed === 0;
    if (count && count.textContent !== String(changed)) count.textContent = String(changed);
  };

  const queue = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(scan);
  };

  document.addEventListener("click", (e) => {
    if (!(e.target instanceof Element)) return;
    if (e.target.closest(".seen-filter")) {
      root.classList.toggle("seen-only");
      queue();
    } else if (e.target.closest(".seen-all") && known) {
      seen = Object.assign({}, known);
      save();
      queue();
    }
  });
  new MutationObserver(queue).observe(document.documentElement, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["data-rev", "data-revs", "data-card", "class"],
  });
  queue();
})();
