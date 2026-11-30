// Drag the board with the mouse, like Trello: sideways, and on a board with lanes (which scrolls
// in its own area) also up and down. On release the board eases to the nearest column edge,
// taking the throw into account.
// Touch keeps native scrolling. A drag that moved does not open the card it started on.
(() => {
  const THRESHOLD = 5;
  const THROW = 200; // ms of momentum projected ahead on release
  let drag = null;
  let glide = 0;

  const stopGlide = () => {
    cancelAnimationFrame(glide);
    glide = 0;
    for (const el of document.querySelectorAll(".columns.dragging")) el.classList.remove("dragging");
  };

  document.addEventListener("pointerdown", (e) => {
    if (e.pointerType !== "mouse" || e.button !== 0) return;
    const columns = e.target.closest && e.target.closest(".columns");
    if (!columns) return;
    stopGlide();
    drag = {
      columns,
      x: e.clientX,
      y: e.clientY,
      left: columns.scrollLeft,
      top: columns.scrollTop,
      moved: false,
      v: 0,
      lastX: e.clientX,
      lastT: e.timeStamp,
    };
  });

  document.addEventListener("pointermove", (e) => {
    if (!drag) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    if (!drag.moved && Math.abs(dx) < THRESHOLD && Math.abs(dy) < THRESHOLD) return;
    if (!drag.moved) {
      drag.moved = true;
      drag.columns.classList.add("dragging");
    }
    const dt = Math.max(1, e.timeStamp - drag.lastT);
    // Smoothed velocity in px per ms, positive when the content moves left.
    drag.v = 0.8 * ((drag.lastX - e.clientX) / dt) + 0.2 * drag.v;
    drag.lastX = e.clientX;
    drag.lastT = e.timeStamp;
    drag.columns.scrollLeft = drag.left - dx;
    // Only a container that scrolls vertically itself (a laned board) moves up and down.
    drag.columns.scrollTop = drag.top - dy;
  });

  const end = (e) => {
    if (!drag) return;
    const { columns, moved } = drag;
    // A pause before release means no throw.
    const v = e.timeStamp - drag.lastT > 80 ? 0 : drag.v;
    drag = null;
    if (!moved) return;
    const swallow = (ev) => {
      ev.stopPropagation();
      ev.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 0);
    // Ease to the column edge nearest to where the throw would have ended.
    const from = columns.scrollLeft;
    const projected = from + v * THROW;
    const base = columns.getBoundingClientRect().left - from;
    // On a laned board the sticky lane labels cover the left; a column edge lands just right of them.
    const corner = columns.querySelector(".lane-corner");
    const covered = corner ? corner.getBoundingClientRect().width + 16 : 0;
    let to = from;
    let best = Infinity;
    for (const col of columns.querySelectorAll(".column, .lane-colhead")) {
      const edge = col.getBoundingClientRect().left - base - covered;
      if (Math.abs(edge - projected) < best) {
        best = Math.abs(edge - projected);
        to = edge;
      }
    }
    to = Math.max(0, Math.min(to, columns.scrollWidth - columns.clientWidth));
    const duration = Math.min(450, 200 + Math.abs(to - from) * 0.5);
    const start = performance.now();
    const step = (now) => {
      const t = Math.min(1, (now - start) / duration);
      columns.scrollLeft = from + (to - from) * (1 - Math.pow(1 - t, 3));
      glide = t < 1 ? requestAnimationFrame(step) : 0;
      // Snapping (CSS) stays off until the glide has landed on its edge.
      if (!glide) columns.classList.remove("dragging");
    };
    glide = requestAnimationFrame(step);
  };
  // "Show less" shrinks a long cell; keep its button where it was on screen (and focused) instead of
  // leaving the board scrolled to where the cell's end used to be.
  document.addEventListener(
    "click",
    (e) => {
      const btn = e.target.closest && e.target.closest(".cell-more");
      if (!btn || btn.getAttribute("aria-expanded") !== "true") return;
      const columns = btn.closest(".columns");
      const cell = btn.closest(".lane-cell");
      if (!columns || !cell) return;
      const before = btn.getBoundingClientRect().top;
      const settle = (tries) => {
        const now = btn.isConnected ? btn : cell.querySelector(".cell-more");
        if (!now || (now.getAttribute("aria-expanded") === "true" && tries > 0)) {
          if (tries > 0) requestAnimationFrame(() => settle(tries - 1));
          return;
        }
        columns.scrollTop += now.getBoundingClientRect().top - before;
        now.focus({ preventScroll: true });
      };
      requestAnimationFrame(() => settle(10));
    },
    true,
  );

  document.addEventListener("pointerup", end);
  document.addEventListener("pointercancel", end);
  document.addEventListener("wheel", stopGlide, { passive: true });
})();
