// Click-to-copy handler for `.copy-code` blocks.
const copyText = async (text) => {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to execCommand fallback.
    }
  }
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.setAttribute('readonly', '');
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  document.body.appendChild(textarea);
  textarea.select();
  try {
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    textarea.remove();
  }
};

const timers = new WeakMap();

document.addEventListener('click', async (event) => {
  const button = event.target.closest('[data-copy-button]');
  if (!button) return;

  const block = button.closest('.copy-code');
  const code = block?.querySelector('pre code') ?? block?.querySelector('pre');
  if (!code) return;

  const text = code.textContent ?? '';
  if (!text) return;

  const ok = await copyText(text);
  if (!ok) return;

  button.classList.add('is-copied');
  button.setAttribute('aria-label', 'Copied');
  button.setAttribute('title', 'Copied!');

  const prev = timers.get(button);
  if (prev) clearTimeout(prev);
  timers.set(
    button,
    setTimeout(() => {
      button.classList.remove('is-copied');
      button.setAttribute('aria-label', 'Copy command');
      button.setAttribute('title', 'Copy to clipboard');
      timers.delete(button);
    }, 1800),
  );
});
