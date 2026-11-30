// Escape closes the topmost dialog (History panel or card dialog) wherever the focus is: after a
// tap the focus can sit on the page instead of the dialog, so the dialog's own key handler never
// sees the key. Clicking the dialog's close button keeps the app state in one place.
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  const buttons = document.querySelectorAll(".overlay .close");
  const top = buttons[buttons.length - 1];
  if (top) {
    e.preventDefault();
    top.click();
  }
});
