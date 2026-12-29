import { $, $$, buildDialog, closeMenu, h, icon, refreshTimes, setViewButton, showMenu, toast } from './core.js';
import { capture } from './motion.js';
import { draft } from './draft.js';
import { shareEditor } from './share-form.js';
import { dashboard } from './admin.js';
import { files } from './files.js';
import { share } from './share.js';
import { account } from './account.js';
import { manageKeys } from './passkeys.js';

const screens = { dashboard, files, activity, settings, connect: account, upload_page: share };
const shell = $('.shell');
const toolbar = $('.main > .library-bar') || $('#library-tools')?.content.firstElementChild;
const librarySearch = toolbar && $('input', toolbar);
const memories = new Map();
let current, pending;

function mount(screen, batch) {
  const life = new AbortController();
  const path = location.pathname;
  const panel = $('.main-inner');
  const memory = memories.get(path) || {};
  memories.set(path, memory);
  const ctx = {
    path, memory, signal: life.signal,
    library: $('[data-library]') ? screen : null,
    active: () => !life.signal.aborted && !panel?.hidden,
    on: (node, type, fn) => node.addEventListener(type, event => {
      if (ctx.active()) fn(event);
    }, { signal: life.signal }),
    busy: () => false,
    guard: fn => { ctx.busy = fn; },
    openShare: (share, entries) => {
      if (!life.signal.aborted && !pending) visit('/' + encodeURIComponent(share.code), 'push', null, { id: share.id, entries, title: share.name });
    },
    refresh: message => {
      if (!life.signal.aborted && !pending) visit(location.href, 'refresh', message);
    },
  };
  current = ctx;
  refreshTimes();
  if (toolbar) showToolbar(ctx.library, memory);
  if ($('[data-library-create]')) {
    ctx.editor = shareEditor();
    draft(ctx, ctx.editor);
  }
  if (ctx.library) layout(ctx);
  const save = screens[screen](ctx, batch);
  ctx.remember = () => {
    memory.scroll = window.scrollY;
    if (ctx.library) memory.query = librarySearch.value;
  };
  ctx.leave = () => {
    save?.();
    life.abort();
    closeMenu();
    for (const dialog of $$('dialog[open]')) dialog.close();
    document.body.classList.remove('is-dragging');
  };
}

// Keep the input, buttons and SVGs mounted across both library tabs.
function showToolbar(screen, memory = {}) {
  if (!screen) return toolbar.remove();
  if (!toolbar.isConnected) $('.main-inner').before(toolbar);
  const kind = screen === 'files' ? 'file' : 'share';
  if (librarySearch.id !== kind + '-search') {
    librarySearch.id = kind + '-search';
    librarySearch.placeholder = 'Search ' + kind + 's';
    librarySearch.setAttribute('aria-label', librarySearch.placeholder);
  }
  const query = memory.query || '';
  if (librarySearch.value !== query) librarySearch.value = query;
  const filter = $('[data-refine]', toolbar);
  filter.classList.toggle('applied', !!memory.applied);
  filter.setAttribute('aria-expanded', String(!!memory.expanded));
  let grid = false;
  try { grid = localStorage.getItem('layout-' + screen) === 'grid'; } catch { /* private storage */ }
  setViewButton($('[data-layout]', toolbar), grid ? 'grid' : 'list');
}

function layout(ctx) {
  const library = $('[data-library]');
  // Tab from the announced page title should reach search before the results.
  const heading = $('.main-inner > h1');
  toolbar.prepend(heading);
  ctx.signal.addEventListener('abort', () => heading.remove(), { once: true });
  const change = $('[data-layout]', toolbar);
  const panel = $('#filters', library);
  const filter = $('[data-refine]', toolbar);
  ctx.search = librarySearch;
  ctx.query = () => (ctx.active() ? librarySearch.value : ctx.memory.query || '').trim().toLowerCase();
  ctx.filterState = active => {
    ctx.memory.applied = active;
    if (ctx.active()) filter.classList.toggle('applied', active);
  };
  panel.hidden = !ctx.memory.expanded;
  ctx.on(filter, 'click', () => {
    panel.hidden = !panel.hidden;
    ctx.memory.expanded = !panel.hidden;
    filter.setAttribute('aria-expanded', String(!panel.hidden));
  });
  library.classList.toggle('grid-mode', change.dataset.layout === 'grid');
  ctx.on(change, 'click', () => {
    const finish = capture(library);
    setViewButton(change, library.classList.toggle('grid-mode') ? 'grid' : 'list');
    finish();
    try { localStorage.setItem('layout-' + ctx.library, change.dataset.layout); } catch { /* private storage */ }
  });
}

function settings(ctx) {
  account(ctx);
  manageKeys(ctx.refresh);
  const buttons = $$('[data-section]');
  const select = key => {
    ctx.memory.section = key;
    for (const b of buttons) b.setAttribute('aria-pressed', String(b.dataset.section === key));
    for (const pane of $$('[data-pane]')) pane.hidden = pane.dataset.pane !== key;
  };
  for (const b of buttons) b.onclick = () => select(b.dataset.section);
  select(ctx.memory.section || 'general');
}

function activity({ memory }) {
  const search = $('#event-search'), kind = $('#event-kind');
  if (!search) return;
  const groups = new Map();
  const day = new Intl.DateTimeFormat(undefined, { dateStyle: 'long' });
  for (const row of $$('[data-event]')) {
    const event = row.dataset.event;
    const type = /^(login|passkey|password)/.test(event) ? 'access'
      : /^(app|mcp|token|access)/.test(event) ? 'apps' : event.startsWith('share') ? 'share' : 'content';
    row.dataset.type = type;
    $('.dot', row).replaceChildren(icon({ access: 'shield', apps: 'plug', share: 'folder', content: 'files' }[type]));
    const label = day.format(new Date($('time', row).dateTime));
    if (!groups.has(label)) {
      const header = h('li', { class: 'feed-date' }, h('h3', {}, label));
      row.before(header);
      groups.set(label, { header, rows: [] });
    }
    groups.get(label).rows.push(row);
  }
  function filter() {
    let count = 0;
    for (const { header, rows } of groups.values()) {
      const matches = [];
      for (const row of rows) {
        row.hidden = (kind.value && row.dataset.type !== kind.value) ||
          !row.textContent.toLowerCase().includes(search.value.trim().toLowerCase());
        row.classList.remove('first', 'last');
        if (!row.hidden) matches.push(row);
      }
      header.hidden = !matches.length;
      count += matches.length;
      matches[0]?.classList.add('first');
      matches.at(-1)?.classList.add('last');
    }
    $('#no-events').hidden = count > 0;
  }
  search.value = memory.query || '';
  kind.value = memory.kind || '';
  search.oninput = kind.onchange = filter;
  filter();
  return () => Object.assign(memory, { query: search.value, kind: kind.value });
}

function selectLibrary(path) {
  for (const link of $$('.nav a')) {
    if (link.pathname === path) link.setAttribute('aria-current', 'page');
    else link.removeAttribute('aria-current');
  }
}

// Only build public controls locally. No previous user's data or cached list is shown.
function previewRoute(href, task, title) {
  const path = new URL(href, location.href).pathname;
  const previous = $('.main-inner');
  const previousNav = $('.nav [aria-current]')?.pathname;
  current.remember();
  const library = { '/admin': 'dashboard', '/admin/files': 'files' }[path];
  const heading = { '/admin/settings': 'Settings', '/admin/connect': 'Connect', '/admin/activity': 'Activity' }[path];
  const screen = h('div', { class: 'route-preview' });
  let action;
  showToolbar(library, memories.get(path));
  if (library) {
    toolbar.addEventListener('click', event => {
      const button = event.target.closest('button');
      if (button) action = button.hasAttribute('data-library-create') ? '[data-library-create]'
        : button.hasAttribute('data-layout') ? '[data-layout]' : '[data-refine]';
    }, { signal: task.signal });
  } else if (heading) {
    screen.append(h('header', { class: 'page-head' }, h('h1', {}, heading)));
  } else {
    screen.append(h('a', { class: 'crumb-back', href: '/admin' }, icon('arrow-left'), ' My shares'),
      h('header', { class: 'folder-head' }, h('div', { class: 'folder-title' }, h('h1', {}, title || 'Shared files'))));
  }
  screen.append(h('div', { class: 'pending-rows', 'aria-hidden': true }, [h('div'), h('div'), h('div')]));
  selectLibrary(heading ? null : library === 'files' ? '/admin/files' : '/admin');
  previous.hidden = true;
  previous.after(screen);
  window.scrollTo(0, 0);
  function restore() {
    screen.remove();
    previous.hidden = false;
    showToolbar(current.library, current.memory);
    selectLibrary(previousNav);
    window.scrollTo(0, current.memory.scroll);
  }
  task.signal.addEventListener('abort', restore, { once: true });
  return () => {
    const focused = document.activeElement === librarySearch;
    if (library) memories.set(path, { ...memories.get(path), query: librarySearch.value });
    task.signal.removeEventListener('abort', restore);
    screen.remove();
    return () => {
      if (action) $(action)?.click();
      return focused || action;
    };
  };
}

// Keep only UI state in memory. The server checks access on every panel request.
async function visit(href, mode = 'push', message, batch, title) {
  pending?.abort();
  pending = null;
  shell.removeAttribute('aria-busy');
  if (current.busy()) {
    if (mode === 'pop') history.pushState(null, '', current.path);
    toast('Finish or stop your upload before leaving.');
    return;
  }
  const task = new AbortController();
  pending = task;
  shell.setAttribute('aria-busy', 'true');
  try {
    const preview = mode !== 'refresh' && previewRoute(href, task, batch?.title || title);
    const response = await fetch(href, {
      signal: task.signal, cache: 'no-store', headers: { Accept: 'text/html', 'X-FileUpload-Panel': '1' },
    });
    if (task.signal.aborted) return;
    if (response.redirected || !response.ok || !response.headers.get('Content-Type')?.includes('text/html')) {
      if (response.status >= 500) throw new Error();
      location.assign(href);
      return;
    }
    const page = new DOMParser().parseFromString(await response.text(), 'text/html');
    if (task.signal.aborted) return;
    const next = $('.shell .main-inner[data-screen]', page);
    const old = $('.main-inner');
    if (!next || !Object.hasOwn(screens, next.dataset.screen) || next.dataset.user !== old.dataset.user) {
      location.assign(href);
      return;
    }
    if (current.busy()) {
      if (mode === 'pop') history.pushState(null, '', current.path);
      toast('An upload is still in progress.');
      return;
    }
    const resume = preview && preview();
    if (!preview) current.remember();
    const settle = !preview && capture(old);
    current.leave();
    if (mode === 'push') history.pushState(null, '', href);
    selectLibrary($('.nav [aria-current]', page)?.getAttribute('href'));
    document.title = page.title;
    old.replaceWith(next);
    mount(next.dataset.screen, batch);
    const handled = resume && resume();
    if (mode !== 'refresh') {
      next.classList.add('arrive');
      const heading = $('h1', current.library ? toolbar : next);
      if (!handled && heading && !$('dialog[open]')) {
        heading.tabIndex = -1;
        heading.focus({ preventScroll: true });
      }
    }
    window.scrollTo(0, current.memory.scroll || 0);
    if (settle) settle(next);
    if (message) toast(message);
  } catch (error) {
    if (!task.signal.aborted) {
      console.error('Panel navigation failed', error);
      if (mode === 'pop') location.replace(href);
      else toast(batch ? 'Share created. Reopen it to add your files.' : 'Could not open this page. Please try again.', 'error');
    }
  } finally {
    if (pending === task) {
      task.abort();
      pending = null;
      shell.removeAttribute('aria-busy');
    }
  }
}

function finder(fromShortcut = false) {
  if ($('dialog[open]')) return;
  const input = h('input', { class: 'input', type: 'search', placeholder: 'Find a share or file…',
    'aria-label': 'Search shares and files', maxLength: 150 });
  const results = h('div', { class: 'matches', 'aria-live': 'polite' });
  const dialog = buildDialog({
    title: 'Search', size: 'finder',
    body: h('div', { class: 'stack-sm' }, h('div', { class: 'search' }, icon('search'), input), results),
  });
  let timer, controller, index;
  function mark(value) {
    const rows = $$('a', results);
    if (!rows.length) return;
    index = (value + rows.length) % rows.length;
    rows.forEach((row, i) => row.classList.toggle('active', i === index));
    rows[index].scrollIntoView({ block: 'nearest' });
  }
  async function search() {
    const task = new AbortController();
    controller = task;
    try {
      const response = await fetch('/admin/search?q=' + encodeURIComponent(input.value.trim()), { signal: task.signal });
      const data = await response.json();
      if (task.signal.aborted) return;
      const rows = data.results.map(item => h('a', {
        href: item.id ? '/admin/files?preview=' + item.id : '/' + encodeURIComponent(item.code),
      }, icon(item.id ? 'file' : 'folder'), h('strong', { class: 'truncate' }, item.name),
      h('small', { class: 'truncate' }, '/' + item.code), icon('enter')));
      results.replaceChildren(...rows);
      if (!rows.length) results.textContent = 'No results';
      else if (document.activeElement === input) mark(0);
    } catch (e) { if (!task.signal.aborted) results.textContent = 'Search unavailable. Try again.'; }
  }
  input.onfocus = () => mark(0);
  input.onblur = () => $('a.active', results)?.classList.remove('active');
  input.oninput = () => {
    clearTimeout(timer);
    controller?.abort();
    results.replaceChildren();
    timer = setTimeout(search, 140);
  };
  input.onkeydown = e => {
    if (e.isComposing) return;
    if (e.key === 'Enter') { e.preventDefault(); $('a.active', results)?.click(); }
    if (['ArrowDown', 'ArrowUp'].includes(e.key)) { e.preventDefault(); mark(index + (e.key === 'ArrowDown' ? 1 : -1)); }
  };
  dialog.addEventListener('close', () => { clearTimeout(timer); controller?.abort(); });
  if (fromShortcut) input.focus();
  search();
}

// A tab opened before an update imports only .main-inner. Keep its symbols
// in that fragment on the wire, then retain them across visits in this tab.
const symbols = $('.main-inner > #workspace-icons');
if (symbols) document.body.prepend(symbols);
mount(shell ? $('.main-inner').dataset.screen : 'upload_page');
window.addEventListener('beforeunload', e => {
  if (current.busy()) { e.preventDefault(); e.returnValue = ''; }
});
if (shell) {
  history.scrollRestoration = 'manual';
  const shortcut = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘K' : 'Ctrl K';
  $('.avatar').onclick = event => showMenu(event.currentTarget, [
    { label: 'Search everywhere  ' + shortcut, icon: 'search', onSelect: finder },
    { label: 'Settings', icon: 'settings', href: '/admin/settings' },
    { label: 'Activity', icon: 'activity', href: '/admin/activity' },
    { label: 'Connect', icon: 'plug', href: '/admin/connect' },
    'divider',
    { label: 'Sign out', icon: 'logout', onSelect: () => $('#logout').requestSubmit() },
  ]);
  document.addEventListener('keydown', e => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); finder(true); }
    if (e.key !== '/' || e.defaultPrevented || e.isComposing || e.ctrlKey || e.metaKey || e.altKey ||
        !librarySearch.isConnected || $('dialog[open]') || e.target.closest('input, textarea, select, [contenteditable]')) return;
    e.preventDefault();
    librarySearch.focus();
  });
  document.addEventListener('click', e => {
    const a = e.target.closest('a[href]');
    if (!a || e.defaultPrevented || e.button || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey ||
        a.target || a.hasAttribute('download') || a.origin !== location.origin || a.hash) return;
    if (!/^\/admin(?:\/(files|activity|settings|connect))?$/.test(a.pathname) &&
        !/^\/[\w-]+$/.test(a.pathname)) return;
    if (['/logout', '/login'].includes(a.pathname)) return;
    e.preventDefault();
    visit(a.href, a.href === location.href ? 'refresh' : 'push', null, null, a.closest('[data-name]')?.dataset.name);
  });
  window.addEventListener('pageshow', event => {
    if (event.persisted) visit(location.href, 'refresh');
  });
  window.addEventListener('popstate', () => visit(location.href, 'pop'));
}
