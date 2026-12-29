import { dismiss } from './motion.js';

// Shared helpers. Everything builds DOM nodes directly; nothing here (or in
// the page modules) assigns HTML strings, so names and notes can never inject markup.

export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

const SVG_NS = 'http://www.w3.org/2000/svg';

export function icon(name, className = '') {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('class', `icon ${className}`.trim());
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG_NS, 'use');
  use.setAttribute('href', `#icon-${name}`);
  svg.append(use);
  return svg;
}

export function setViewButton(button, view) {
  if (button.dataset.layout === view && button.title) return;
  button.dataset.layout = view;
  button.title = view === 'grid' ? 'List view' : 'Grid view';
  button.setAttribute('aria-label', button.title);
}

export function syncSelectAll(input, selected, total) {
  input.disabled = !total;
  input.checked = total > 0 && selected === total;
  input.indeterminate = selected > 0 && selected < total;
}

// Keep matching rows attached while filtering, including their images and focus.
export function syncRows(parent, rows) {
  if (!rows.length || !parent.childElementCount) return parent.replaceChildren(...rows);
  const keep = new Set(rows);
  for (const node of [...parent.children]) if (!keep.has(node)) node.remove();
  let next = parent.firstElementChild;
  for (const row of rows) {
    if (row === next) next = next.nextElementSibling;
    else parent.insertBefore(row, next);
  }
}

export function thumbnail(item) {
  if (!item.thumb_url) return icon(item.kind || 'file');
  // Set loading before src so WebKit doesn't start an eager request.
  return h('img', {
    alt: '', loading: 'lazy', decoding: 'async',
    onerror: event => event.currentTarget.replaceWith(icon(item.kind || 'file')),
    src: item.thumb_url,
  });
}

/** h('button', {class: 'btn', onclick: fn}, icon('x'), 'Close') */
export function h(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key.startsWith('on') && typeof value === 'function') {
      node.addEventListener(key.slice(2), value);
    } else if (key === 'dataset') {
      Object.assign(node.dataset, value);
    } else if (key === 'class') {
      node.className = value;
    } else if (key in node && key !== 'list' && key !== 'form') {
      node[key] = value;
    } else {
      node.setAttribute(key, value === true ? '' : value);
    }
  }
  node.append(...children.flat().filter((child) => child !== null && child !== undefined && child !== false));
  return node;
}

// --- Network ---------------------------------------------------------------

export async function api(url, { method = 'GET', json, body } = {}) {
  const options = { method, headers: { Accept: 'application/json' }, credentials: 'same-origin' };
  if (json !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(json);
    options.method = method === 'GET' ? 'POST' : method;
  } else if (body !== undefined) {
    options.body = body;
    options.method = method === 'GET' ? 'POST' : method;
  }
  let response;
  try {
    response = await fetch(url, options);
  } catch (cause) {
    throw new Error('No connection to the server. Check your network and try again.');
  }
  let data = null;
  try { data = await response.json(); } catch (cause) { /* not JSON */ }
  if (response.redirected && new URL(response.url).pathname === '/login') {
    throw new Error('Your session expired. Reload to sign in again.');
  }
  if (!response.ok || (data && data.success === false)) {
    const error = new Error((data && data.error) || `Request failed (${response.status})`);
    error.status = response.status;
    error.data = data;
    throw error;
  }
  return data;
}

// --- Formatting ------------------------------------------------------------

export function formatBytes(bytes) {
  let value = Number(bytes) || 0;
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit += 1; }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

export function itemInfo(item) {
  if (item.type === 'file') return formatBytes(item.size);
  return item.type === 'url' ? 'Link' : 'Note';
}

const RELATIVE = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });
const DATE_TIME = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
export const compareNames = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' }).compare;
const STEPS = [['year', 31536000], ['month', 2592000], ['day', 86400], ['hour', 3600], ['minute', 60]];

/** "3 hours ago" / "in 2 days" */
export function relativeTime(iso) {
  if (!iso) return '';
  const seconds = (new Date(iso).getTime() - Date.now()) / 1000;
  for (const [unit, size] of STEPS) {
    if (Math.abs(seconds) >= size) return RELATIVE.format(Math.round(seconds / size), unit);
  }
  return 'just now';
}

export function formatDate(iso) {
  if (!iso) return '';
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? '' : DATE_TIME.format(date);
}

/** Value for <input type="datetime-local"> in the viewer's own time zone. */
export function toLocalInput(iso) {
  if (!iso) return '';
  const date = new Date(iso);
  const local = new Date(date.getTime() - date.getTimezoneOffset() * 60000);
  return local.toISOString().slice(0, 16);
}

export function fromLocalInput(value) {
  return value ? new Date(value).toISOString() : null;
}

// --- Feedback --------------------------------------------------------------

let toastHost = null;

export function toast(message, kind = 'info') {
  if (!toastHost) {
    toastHost = h('div', { class: 'toasts', role: 'status', 'aria-live': 'polite' });
    document.body.append(toastHost);
  }
  // A modal <dialog> sits in the top layer; move the host inside it so
  // messages stay visible while a dialog is open.
  const openDialog = $$('dialog[open]').pop();
  (openDialog || document.body).append(toastHost);
  const node = h('div', { class: `toast ${kind === 'error' ? 'is-error' : ''}` },
    icon(kind === 'error' ? 'alert' : 'check'), h('span', {}, message));
  toastHost.append(node);
  setTimeout(() => dismiss(node), kind === 'error' ? 6000 : 3200);
}

export async function copyText(text, label = 'Copied') {
  try {
    await navigator.clipboard.writeText(text);
    toast(label);
  } catch (cause) {
    // Clipboard API needs a secure context; fall back to a manual copy prompt.
    window.prompt('Copy this:', text);
  }
}

// WebKit can show a focus ring after a tap, including when a dialog returns focus.
const page = document.documentElement;
document.addEventListener('pointerdown', () => page.toggleAttribute('data-pointer', true), true);
document.addEventListener('keydown', event => {
  if (event.key === 'Tab' || event.metaKey || event.ctrlKey ||
      (event.key !== 'Escape' && !event.target.matches?.('.input, #viewer-title'))) {
    page.removeAttribute('data-pointer');
  }
}, true);

// --- Dialogs ---------------------------------------------------------------

export function showDialog(dialog) {
  if (!dialog.dataset.wired) {
    dialog.dataset.wired = '1';
    // Start on the title so opening a dialog never activates an action or a keyboard.
    const title = $('.dialog-head h2, #viewer-title', dialog);
    if (title) {
      title.tabIndex = -1;
      title.autofocus = true;
    }
    dialog.addEventListener('click', (event) => {
      if (dialog.getAttribute('aria-busy') === 'true') return;
      if (event.target.closest('[data-close]')) dialog.close();
      else if (event.target === dialog) {
        const box = dialog.getBoundingClientRect();
        if (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom) dialog.close();
      }
    });
  }
  dialog.showModal();
  return dialog;
}

// Keep the contents visible while the native dialog fades out. A reopened
// dialog must keep its new contents if the old transition was interrupted.
export function afterClose(dialog, cleanup) {
  const transitions = dialog.getAnimations?.().filter(a => a.transitionProperty === 'opacity') || [];
  Promise.allSettled(transitions.map(a => a.finished)).then(() => {
    if (!dialog.open) cleanup();
  });
}

/** Build, show and clean up a one-off dialog. */
export function buildDialog({ title, body, footer, size = '' }) {
  const dialog = h('dialog', { class: `dialog ${size}`.trim(), 'aria-label': title },
    h('div', { class: 'dialog-head' },
      h('h2', {}, title),
      h('button', { class: 'icon-btn', type: 'button', 'data-close': true, 'aria-label': 'Close' }, icon('x'))),
    h('div', { class: 'dialog-body' }, body),
    footer ? h('div', { class: 'dialog-foot' }, footer) : null);
  document.body.append(dialog);
  dialog.addEventListener('close', () => afterClose(dialog, () => dialog.remove()));
  return showDialog(dialog);
}

export function confirmDialog({ title, message, confirm = 'Confirm', danger = false }) {
  return new Promise((resolve) => {
    let answer = false;
    const dialog = buildDialog({
      title,
      size: 'dialog-sm',
      body: h('p', { class: 'muted' }, message),
      footer: [
        h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Cancel'),
        h('button', {
          class: `btn ${danger ? 'btn-danger-solid' : 'btn-primary'}`,
          type: 'button',
          onclick: () => { answer = true; dialog.close(); },
        }, confirm),
      ],
    });
    dialog.addEventListener('close', () => resolve(answer));
  });
}

export function promptDialog({ title, label, value = '', confirm = 'Save', type = 'text', hint = '' }) {
  return new Promise((resolve) => {
    let answer = null;
    const input = h('input', { class: 'input', type, value, required: type !== 'datetime-local', id: 'prompt-input' });
    const form = h('form', { class: 'stack-sm', onsubmit: (event) => { event.preventDefault(); answer = input.value; dialog.close(); } },
      h('div', { class: 'field' }, h('label', { for: 'prompt-input' }, label), input, hint ? h('span', { class: 'hint' }, hint) : null));
    const dialog = buildDialog({
      title,
      size: 'dialog-sm',
      body: form,
      footer: [
        h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Cancel'),
        h('button', { class: 'btn btn-primary', type: 'button', onclick: () => form.requestSubmit() }, confirm),
      ],
    });
    dialog.addEventListener('close', () => resolve(answer));
  });
}

// --- Menus -----------------------------------------------------------------

let openMenu = null;
let menuTrigger = null;

export function closeMenu() {
  menuTrigger?.setAttribute('aria-expanded', 'false');
  menuTrigger = null;
  dismiss(openMenu);
  openMenu = null;
}

/** items: [{label, icon, onSelect, href, danger}] or 'divider' */
export function showMenu(anchor, items) {
  const toggling = anchor === menuTrigger;
  closeMenu();
  if (toggling) return;
  menuTrigger = anchor;
  anchor.setAttribute('aria-expanded', 'true');
  const menu = h('div', { class: 'menu', role: 'menu', tabIndex: -1 });
  for (const item of items.filter(Boolean)) {
    if (item === 'divider') { menu.append(h('hr')); continue; }
    const content = [icon(item.icon || 'chevron-right'), h('span', {}, item.label)];
    const node = item.href
      ? h('a', { href: item.href, role: 'menuitem', target: item.newTab ? '_blank' : null, rel: item.newTab ? 'noopener noreferrer' : null, download: item.download ? '' : null }, content)
      : h('button', { type: 'button', role: 'menuitem', class: item.danger ? 'is-danger' : '' }, content);
    node.addEventListener('click', event => {
      closeMenu();
      if (!event.detail) anchor.focus({ preventScroll: true });
      item.onSelect?.();
    });
    menu.append(node);
  }
  (anchor.closest('dialog[open]') || document.body).append(menu);
  const rect = anchor.getBoundingClientRect();
  const box = menu.getBoundingClientRect();
  const left = Math.max(8, Math.min(rect.right - box.width, window.innerWidth - box.width - 8));
  const below = rect.bottom + 6;
  const top = below + box.height > window.innerHeight - 8 ? Math.max(8, rect.top - box.height - 6) : below;
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
  openMenu = menu;
  const options = $$('button,a', menu);
  menu.addEventListener('keydown', event => {
    const index = options.indexOf(document.activeElement);
    const steps = { ArrowDown: index + 1, ArrowUp: index < 0 ? -1 : index - 1, Home: 0, End: options.length - 1 };
    if (Object.hasOwn(steps, event.key)) {
      event.preventDefault();
      options[(steps[event.key] + options.length) % options.length].focus({ preventScroll: true });
    } else if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      closeMenu();
      anchor.focus({ preventScroll: true });
    }
  });
  const start = page.hasAttribute('data-pointer') ? menu : options[0];
  start?.focus({ preventScroll: true });
}

document.addEventListener('click', (event) => {
  if (openMenu && !openMenu.contains(event.target) && !event.target.closest('[data-menu]')) closeMenu();
}, true);
document.addEventListener('keydown', (event) => { if (event.key === 'Escape') closeMenu(); });
window.addEventListener('scroll', e => { if (openMenu && e.target !== openMenu) closeMenu(); }, true);
window.addEventListener('resize', closeMenu);

// --- Page chrome -----------------------------------------------------------

export function refreshTimes() {
  for (const node of $$('time[data-relative]')) {
    node.textContent = relativeTime(node.dateTime);
    node.title = formatDate(node.dateTime);
  }
  for (const node of $$('time[data-date]')) node.textContent = formatDate(node.dateTime);
}

document.addEventListener('click', (event) => {
  const copy = event.target.closest('[data-copy]');
  if (copy) copyText(copy.dataset.copy, copy.dataset.copyLabel || 'Copied');
});

refreshTimes();
setInterval(refreshTimes, 60000);

// Keep query strings and fragments of pasted links out of server access logs.
const codeInput = $('#code');
codeInput?.form?.addEventListener('submit', () => {
  const value = codeInput.value.trim().split(/[?#]/, 1)[0].replace(/\/+$/, '');
  codeInput.value = value.split('/').pop() || '';
});
