// Interactive before/after comparison sliders and snap-scroll carousels.

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

function initCompare(stage: HTMLElement): void {
  let percent = 50;
  let dragging = false;

  const setPercent = (next: number): void => {
    percent = clamp(Math.round(next * 10) / 10, 0, 100);
    stage.style.setProperty("--x", `${percent}%`);
    stage.setAttribute("aria-valuenow", String(Math.round(percent)));
  };

  const updateFromClientX = (clientX: number): void => {
    const rect = stage.getBoundingClientRect();
    if (rect.width <= 0) return;
    setPercent(((clientX - rect.left) / rect.width) * 100);
  };

  stage.addEventListener("pointerdown", (e: PointerEvent) => {
    if (e.button !== 0 && e.pointerType === "mouse") return;
    dragging = true;
    e.stopPropagation();
    stage.setPointerCapture(e.pointerId);
    stage.classList.add("is-dragging");
    updateFromClientX(e.clientX);
  });

  stage.addEventListener("pointermove", (e: PointerEvent) => {
    if (!dragging) return;
    e.stopPropagation();
    updateFromClientX(e.clientX);
  });

  const endDrag = (e: PointerEvent): void => {
    if (!dragging) return;
    dragging = false;
    e.stopPropagation();
    stage.classList.remove("is-dragging");
    if (stage.hasPointerCapture(e.pointerId)) {
      stage.releasePointerCapture(e.pointerId);
    }
  };

  stage.addEventListener("pointerup", endDrag);
  stage.addEventListener("pointercancel", endDrag);

  stage.addEventListener("keydown", (e: KeyboardEvent) => {
    const step = e.shiftKey ? 10 : 2;
    switch (e.key) {
      case "ArrowLeft":
        e.preventDefault();
        setPercent(percent - step);
        break;
      case "ArrowRight":
        e.preventDefault();
        setPercent(percent + step);
        break;
      case "Home":
        e.preventDefault();
        setPercent(0);
        break;
      case "End":
        e.preventDefault();
        setPercent(100);
        break;
    }
  });
}

function initCarousel(root: HTMLElement): void {
  const track = root.querySelector<HTMLElement>(".carousel-track");
  const slides = Array.from(root.querySelectorAll<HTMLElement>(".carousel-slide"));
  const prevBtn = root.querySelector<HTMLButtonElement>(".carousel-prev");
  const nextBtn = root.querySelector<HTMLButtonElement>(".carousel-next");
  const dots = Array.from(root.querySelectorAll<HTMLButtonElement>(".carousel-dot"));
  const status = root.querySelector<HTMLElement>(".carousel-status");

  if (!track || slides.length === 0) return;

  let active = 0;

  const syncUi = (idx: number): void => {
    active = clamp(idx, 0, slides.length - 1);
    dots.forEach((dot, i) => {
      const isCurrent = i === active;
      dot.classList.toggle("is-active", isCurrent);
      dot.setAttribute("aria-pressed", isCurrent ? "true" : "false");
    });
    if (status) status.textContent = `${active + 1} / ${slides.length}`;
    if (prevBtn) prevBtn.disabled = active === 0;
    if (nextBtn) nextBtn.disabled = active === slides.length - 1;
  };

  const scrollToSlide = (idx: number): void => {
    const target = clamp(idx, 0, slides.length - 1);
    const slide = slides[target];
    if (!slide) return;
    track.scrollTo({ left: slide.offsetLeft, behavior: "smooth" });
    syncUi(target);
  };

  prevBtn?.addEventListener("click", () => scrollToSlide(active - 1));
  nextBtn?.addEventListener("click", () => scrollToSlide(active + 1));
  dots.forEach((dot, i) => dot.addEventListener("click", () => scrollToSlide(i)));

  let scrollRaf = 0;
  track.addEventListener(
    "scroll",
    () => {
      if (scrollRaf) return;
      scrollRaf = requestAnimationFrame(() => {
        scrollRaf = 0;
        const width = track.clientWidth;
        if (width > 0) {
          syncUi(Math.round(track.scrollLeft / width));
        }
      });
    },
    { passive: true },
  );

  syncUi(0);
}

document.querySelectorAll<HTMLElement>(".imgcmp-stage").forEach(initCompare);
document.querySelectorAll<HTMLElement>(".carousel").forEach(initCarousel);
