// Click a screenshot in a page to see it full size; Esc, a click or the
// back of the dialog closes it.
(() => {
  const open = (img) => {
    const dialog = document.createElement("dialog");
    dialog.className = "zoom";
    const big = img.cloneNode();
    big.removeAttribute("width");
    big.removeAttribute("height");
    big.sizes = "100vw";
    dialog.append(big);
    dialog.addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", () => dialog.remove());
    document.body.append(dialog);
    dialog.showModal();
  };
  const init = () => {
    for (const img of document.querySelectorAll(".sl-markdown-content img")) {
      if (img.closest("a")) continue;
      img.classList.add("zoomable");
      img.tabIndex = 0;
      img.setAttribute("role", "button");
      img.setAttribute("aria-label", `${img.alt || "Screenshot"}: show full size`);
      img.addEventListener("click", () => open(img));
      img.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          open(img);
        }
      });
    }
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();
