// Text controls also match :focus-visible after a click. Keep keyboard rings
// off until Tab navigation resumes, including inside portals and modal traps.
const tabFocus = "data-tab-focus";
document.addEventListener("keydown", event => {
  if (event.key === "Tab" && !event.defaultPrevented && !event.altKey && !event.ctrlKey && !event.metaKey) {
    document.documentElement.setAttribute(tabFocus, "");
  }
}, true);
document.addEventListener("pointerdown", () => document.documentElement.removeAttribute(tabFocus), true);
