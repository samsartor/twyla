// Interactive hover/focus/tap citation popovers.
//
// Each page carries a hidden `.cite-refs` container whose entries hold the
// full reference for every cited work (matching by `<a role="doc-biblioref">`
// href). Hovering or focusing an in-text `[n]` citation opens the popover
// beside the link; on touch screens, first tap opens it and second tap follows
// the link.

const SELECTOR = 'a[role="doc-biblioref"]';

function initCitations() {
  const refs = new Map<string, HTMLElement>();
  for (const link of document.querySelectorAll(`.cite-refs ${SELECTOR}`)) {
    const href = link.getAttribute('href');
    if (href && link.parentElement) refs.set(href, link.parentElement);
  }
  if (refs.size === 0) return;

  const isInText = (el: Element) => !el.closest('.cite-refs, .cite-pop');

  // If the bibliography entry includes an external URL (`data-url`), point the
  // in-text link straight there while remembering its bibliography href.
  for (const link of document.querySelectorAll<HTMLAnchorElement>(SELECTOR)) {
    const href = link.getAttribute('href') ?? '';
    const externalUrl = refs.get(href)?.dataset.url;
    if (!externalUrl || !isInText(link)) continue;
    link.dataset.bib = href;
    link.href = externalUrl;
    link.target = '_blank';
    link.rel = 'noopener';
  }

  const pop = document.createElement('div');
  pop.className = 'cite-pop';
  pop.setAttribute('role', 'tooltip');
  pop.id = 'cite-pop';
  document.body.append(pop);

  let active: HTMLAnchorElement | null = null;
  let hideTimer: number | undefined;
  const noHover = window.matchMedia('(hover: none)');

  const isCite = (target: EventTarget | null): target is HTMLAnchorElement =>
    target instanceof HTMLAnchorElement && target.matches(SELECTOR) && isInText(target);

  function show(link: HTMLAnchorElement) {
    const entry = refs.get(link.dataset.bib ?? link.getAttribute('href') ?? '');
    if (!entry) return;
    clearTimeout(hideTimer);
    if (active !== link) {
      active?.removeAttribute('aria-describedby');
      pop.replaceChildren(...[...entry.childNodes].map((node) => node.cloneNode(true)));
      active = link;
      link.setAttribute('aria-describedby', pop.id);
    }
    pop.classList.add('--open');

    const rect = link.getBoundingClientRect();
    const pad = 10;
    const left = Math.min(
      Math.max(rect.left - 12, pad),
      window.innerWidth - pop.offsetWidth - pad,
    );
    const fitsBelow = rect.bottom + 8 + pop.offsetHeight < window.innerHeight;
    const top = fitsBelow ? rect.bottom + 8 : rect.top - 8 - pop.offsetHeight;
    pop.style.left = `${left + window.scrollX}px`;
    pop.style.top = `${top + window.scrollY}px`;
  }

  function hide() {
    pop.classList.remove('--open');
    active?.removeAttribute('aria-describedby');
    active = null;
  }

  const hideSoon = () => {
    clearTimeout(hideTimer);
    hideTimer = window.setTimeout(hide, 180);
  };

  document.addEventListener('mouseover', (e) => {
    if (isCite(e.target)) show(e.target);
    else if (pop.contains(e.target as Node)) clearTimeout(hideTimer);
  });
  document.addEventListener('mouseout', (e) => {
    if (isCite(e.target) || pop.contains(e.target as Node)) hideSoon();
  });
  document.addEventListener('focusin', (e) => {
    if (isCite(e.target)) show(e.target);
  });
  document.addEventListener('focusout', (e) => {
    if (isCite(e.target)) hideSoon();
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') hide();
  });
  document.addEventListener('click', (e) => {
    const target = e.target as Element;
    const link = target.closest?.(SELECTOR) ?? null;
    if (noHover.matches && isCite(link) && active !== link) {
      e.preventDefault();
      show(link);
    } else if (!pop.contains(target)) {
      hide();
    }
  });
  window.addEventListener('resize', hide);
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', initCitations);
} else {
  initCitations();
}
