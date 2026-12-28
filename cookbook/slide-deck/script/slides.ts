// Keyboard, button, swipe, and URL-hash controller for the Twyla slide deck.

const deck = document.querySelector<HTMLElement>(".deck");
if (deck) {
  const slides = Array.from(deck.querySelectorAll<HTMLElement>(".slide"));
  const fill = deck.querySelector<HTMLElement>(".deck-progress-fill");
  const counter = deck.querySelector<HTMLElement>(".deck-counter");
  const prevBtn = deck.querySelector<HTMLButtonElement>(".deck-prev");
  const nextBtn = deck.querySelector<HTMLButtonElement>(".deck-next");
  const fsBtn = deck.querySelector<HTMLButtonElement>(".deck-fullscreen");

  if (slides.length > 0) {
    let index = 0;
    let activeIndex = -1;

    const clamp = (i: number): number => Math.max(0, Math.min(slides.length - 1, i));

    const indexFromHash = (): number => {
      const parsed = parseInt((location.hash || "").replace(/^#/, ""), 10);
      return Number.isNaN(parsed) ? 0 : clamp(parsed - 1);
    };

    const render = (): void => {
      slides.forEach((slide, i) => {
        slide.classList.toggle("is-active", i === index);
        slide.classList.toggle("is-prev", i === activeIndex && activeIndex !== index);
        slide.setAttribute("aria-hidden", i === index ? "false" : "true");
      });
      activeIndex = index;

      if (fill) {
        fill.style.width = `${((index + 1) / slides.length) * 100}%`;
      }
      if (counter) {
        counter.textContent = `${index + 1} / ${slides.length}`;
      }
      if (prevBtn) prevBtn.disabled = index === 0;
      if (nextBtn) nextBtn.disabled = index === slides.length - 1;
    };

    const go = (target: number): void => {
      index = clamp(target);
      const hash = `#${index + 1}`;
      if (location.hash !== hash) {
        history.replaceState(null, "", hash);
      }
      render();
    };

    const next = (): void => go(index + 1);
    const prev = (): void => go(index - 1);

    const toggleFullscreen = (): void => {
      if (document.fullscreenElement) {
        void document.exitFullscreen();
      } else if (deck.requestFullscreen) {
        void deck.requestFullscreen();
      }
    };

    document.addEventListener("keydown", (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      switch (e.key) {
        case "ArrowRight":
        case "ArrowDown":
        case "PageDown":
        case " ":
        case "l":
        case "j":
          e.preventDefault();
          next();
          break;
        case "ArrowLeft":
        case "ArrowUp":
        case "PageUp":
        case "h":
        case "k":
          e.preventDefault();
          prev();
          break;
        case "Home":
          e.preventDefault();
          go(0);
          break;
        case "End":
          e.preventDefault();
          go(slides.length - 1);
          break;
        case "f":
        case "F":
          e.preventDefault();
          toggleFullscreen();
          break;
      }
    });

    prevBtn?.addEventListener("click", prev);
    nextBtn?.addEventListener("click", next);
    fsBtn?.addEventListener("click", toggleFullscreen);

    document.addEventListener("fullscreenchange", () => {
      fsBtn?.setAttribute("aria-pressed", document.fullscreenElement ? "true" : "false");
    });

    let touchStartX: number | null = null;
    deck.addEventListener(
      "touchstart",
      (e: TouchEvent) => {
        touchStartX = e.changedTouches[0]?.clientX ?? null;
      },
      { passive: true },
    );
    deck.addEventListener(
      "touchend",
      (e: TouchEvent) => {
        if (touchStartX === null) return;
        const endX = e.changedTouches[0]?.clientX ?? touchStartX;
        const dx = endX - touchStartX;
        if (Math.abs(dx) > 40) {
          if (dx < 0) next();
          else prev();
        }
        touchStartX = null;
      },
      { passive: true },
    );

    window.addEventListener("hashchange", () => go(indexFromHash()));
    go(indexFromHash());
  }
}
