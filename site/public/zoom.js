// Screenshots open full size. On a phone the full-size picture keeps a
// readable width and scrolls sideways; Esc, the close button or a tap on
// the picture closes it.
(() => {
  const open = (img) => {
    const dialog = document.createElement("dialog");
    dialog.className = "zoom";
    dialog.setAttribute("aria-label", img.alt || "Screenshot");

    const scroller = document.createElement("div");
    scroller.className = "scroller";
    const big = document.createElement("img");
    // The largest picture the page offers, not the one sized for the page.
    const largest = (img.srcset || "").split(",").map((c) => c.trim().split(/\s+/)[0]).filter(Boolean).pop();
    big.src = largest || img.currentSrc || img.src;
    big.alt = img.alt;
    scroller.append(big);

    const close = document.createElement("button");
    close.className = "close";
    close.type = "button";
    close.setAttribute("aria-label", "Close");
    close.textContent = "×";

    const hint = document.createElement("p");
    hint.className = "hint";
    hint.textContent = "Swipe to move around";

    dialog.append(scroller, close, hint);
    close.addEventListener("click", () => dialog.close());
    big.addEventListener("click", () => {
      if (matchMedia("(min-width: 50.01rem)").matches) dialog.close();
    });
    dialog.addEventListener("click", (e) => e.target === dialog && dialog.close());
    dialog.addEventListener("close", () => {
      dialog.remove();
      img.focus({ preventScroll: true });
    });
    document.body.append(dialog);
    dialog.showModal();
    // Start a wide picture at its left edge, where the app's menu is.
    scroller.scrollLeft = 0;
  };

  const init = () => {
    for (const img of document.querySelectorAll(".sl-markdown-content img, img[data-zoom]")) {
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
