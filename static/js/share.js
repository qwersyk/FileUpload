import { capture, removeRows } from './motion.js';
import { droppedFiles } from './transfer.js';
// The share page: unlock, upload, browse, preview, and (for the owner) manage.
import {
  $, $$, api, buildDialog, compareNames, confirmDialog, copyText, formatBytes, formatDate, fromLocalInput,
  h, icon, itemInfo, promptDialog, relativeTime, setViewButton, showDialog, showMenu,
  syncRows, syncSelectAll, thumbnail, toLocalInput, toast,
} from './core.js';

import { createViewer } from './viewer.js';
import { shareEditor } from './share-form.js';

export function share({ on, signal, memory, guard }, batch) {
  const root = $('#folder-view');
  const code = root.dataset.code;
  const body = $('#folder-body');
  const base = `/${encodeURIComponent(code)}`;

  const KIND_FILTERS = [
    ['all', 'Everything', null],
    ['image', 'Images', ['image']],
    ['media', 'Video and audio', ['video', 'audio']],
    ['docs', 'Documents', ['pdf', 'document', 'text']],
    ['code', 'Code and web pages', ['code', 'html']],
    ['archive', 'Archives', ['archive']],
    ['link', 'Links', ['link']],
    ['note', 'Notes', ['note']],
    ['file', 'Other files', ['file']],
  ];
  const SORTS = {
    newest: (a, b) => b.uploaded_at.localeCompare(a.uploaded_at),
    oldest: (a, b) => a.uploaded_at.localeCompare(b.uploaded_at),
    name: (a, b) => compareNames(a.name, b.name),
    size: (a, b) => b.size - a.size,
  };


  const state = {
    share: null,
    access: null,
    uploads: [],
    view: readPref('view', 'grid'),
    sort: readPref('sort', 'newest'),
    kind: memory.kind || 'all',
    query: memory.query || '',
    folder: memory.folder || '',
    selected: new Set(memory.selected),
  };
  let shownItems = [];
  let itemNodes = new Map();
  let lastPayload = '';
  let mountedFor = '';
  const openShareForm = $('#share-form') && shareEditor();
  let request = 0;

  function readPref(key, fallback) {
    try { return localStorage.getItem(`share-${key}`) || fallback; } catch (cause) { return fallback; }
  }
  function writePref(key, value) {
    try { localStorage.setItem(`share-${key}`, value); } catch (cause) { /* not persisted */ }
  }

  // --- Loading ---------------------------------------------------------------

  async function load({ force = false } = {}) {
    if (signal.aborted) return;
    const version = ++request;
    let payload;
    try {
      payload = await api(`/api/session/${encodeURIComponent(code)}/info`);
    } catch (error) {
      if (!state.share) body.replaceChildren(h('p', { class: 'alert alert-error' }, icon('alert'), error.message));
      return;
    }
    if (!signal.aborted && version === request) apply(payload, force);
  }

  function apply(payload, force) {
    const serialized = JSON.stringify(payload);
    if (!force && serialized === lastPayload) return;
    lastPayload = serialized;
    state.share = payload.share;
    state.access = payload.access;
    state.uploads = payload.uploads;
    const ids = new Set(state.uploads.map((item) => item.id));
    for (const id of [...state.selected]) if (!ids.has(id)) state.selected.delete(id);
    render();
  }

  function render() {
    renderHead();
    const { access } = state;
    const signature = JSON.stringify(access);
    if (signature !== mountedFor) {
      mountedFor = signature;
      mount();
    }
    if (access.can_view) renderBrowser();
    else {
      shownItems = [];
      state.selected.clear();
      root.classList.remove('has-selection');
    }
  }

  // --- Header ----------------------------------------------------------------

  function renderHead() {
    const { share, access } = state;
    const title = share.name || 'Shared files';
    $('.folder-title h1', root).textContent = title;
    document.title = (share.name || share.code) + ' · FileUpload';
    const note = $('#share-note');
    note.hidden = !share.note;
    note.textContent = share.note || '';

    const facts = [];
    if (access.can_view || access.can_upload) {
      if (access.can_view) {
        const count = share.max_files
          ? `${share.items} of ${share.max_files} items`
          : `${share.items} ${share.items === 1 ? 'item' : 'items'}`;
        const size = share.max_size_mb
          ? `${formatBytes(share.bytes)} of ${formatBytes(share.max_size_mb * 1048576)}`
          : formatBytes(share.bytes);
        facts.push(share.bytes || share.max_size_mb ? `${count}, ${size}` : count);
      }
      if (share.expires_at) {
        facts.push(`${new Date(share.expires_at) < new Date() ? 'closed' : 'closes'} ${relativeTime(share.expires_at)}`);
      }
      if (share.max_downloads) facts.push(`${Math.max(0, share.max_downloads - share.download_count)} downloads left`);
    }
    if (!share.allow_download && !share.allow_upload) facts.push('private');
    else if (!share.allow_download) facts.push('upload only');
    else if (!share.allow_upload) facts.push('download only');

    const line = facts.join(' · ');
    const meta = $('#share-meta');
    meta.replaceChildren();
    if (access.owner && access.state !== 'active') {
      meta.append(h('span', { class: `chip chip-${access.state}` }, labelForState(access.state)), ' ');
    }
    meta.append(line.charAt(0).toUpperCase() + line.slice(1));
    $('#folder-options').onclick = event => showMenu(event.currentTarget, [
      access.owner && { label: 'Share settings', icon: 'settings', onSelect: openSettings },
      { label: 'Show QR code', icon: 'qr', onSelect: showQr },
      access.can_view && downloadItems().length && !downloadItems().some(item => item.type === 'file') &&
        { label: 'Export as ZIP', icon: 'download', onSelect: () => downloadZip(downloadItems()) },
    ]);
  }

  function labelForState(value) {
    return { active: 'Active', paused: 'Paused', expired: 'Expired', exhausted: 'Download limit reached' }[value] || value;
  }

  async function openSettings() {
    try {
      const { session } = await api(`/admin/session/${state.share.id}/get`);
      if (!signal.aborted) openShareForm(session, () => { toast('Saved'); load({ force: true }); });
    } catch (error) { toast(error.message, 'error'); }
  }

  // --- Page skeleton ---------------------------------------------------------

  function mount() {
    const { access, share } = state;
    itemNodes.clear();
    selectionBar?.remove();
    selectionBar = null;
    body.replaceChildren();
    $('#add-items').replaceChildren();

    if (access.needs_pin) { body.append(pinGate()); return; }
    if (access.state !== 'active' && !access.owner) {
      body.append(h('div', { class: 'panel empty' }, icon('clock'),
        h('h2', {}, closedTitle(access.state)),
        h('p', {}, 'Ask the person who sent you this link for a new one.')));
      return;
    }
    if (access.owner && access.state !== 'active') {
      body.append(h('p', { class: 'alert alert-warn' }, icon('alert'),
        h('span', {}, `${closedTitle(access.state)}. Visitors cannot open it until you change that in Settings.`)));
    }
    if (access.can_upload) body.append(uploader());
    if (access.can_view) {
      body.append(browserSkeleton());
    } else if (access.can_upload) {
      body.append(h('p', { class: 'alert', id: 'dropbox-note' }, icon('inbox'),
        h('span', {}, 'Only the owner can see what you upload.')));
    } else {
      body.append(h('div', { class: 'panel empty' }, icon('lock'), h('h2', {}, 'Nothing to show'),
        h('p', {}, share.allow_upload ? '' : 'This share is not open to visitors right now.')));
    }
  }

  function closedTitle(value) {
    return {
      paused: 'This share is paused',
      expired: 'This share has expired',
      exhausted: 'This share reached its download limit',
    }[value] || 'This share is closed';
  }

  function pinGate() {
    const input = h('input', {
      class: 'input pin-input', id: 'pin', type: 'password', autocomplete: 'off', inputmode: 'text',
      required: true, 'aria-describedby': 'pin-error',
    });
    const error = h('p', { class: 'alert alert-error', id: 'pin-error', role: 'alert', hidden: true });
    const submit = h('button', { class: 'btn btn-primary btn-lg btn-block', type: 'submit' }, 'Unlock');
    const form = h('form', {
      class: 'panel gate',
      onsubmit: async (event) => {
        event.preventDefault();
        submit.disabled = true;
        try {
          await api(`${base}/verify-pin`, { json: { pin: input.value } });
          await load({ force: true });
        } catch (cause) {
          error.textContent = cause.message;
          error.hidden = false;
          if (document.activeElement === input) input.select();
        } finally { submit.disabled = false; }
      },
    },
    h('span', { class: 'icon-badge' }, icon('lock')),
    h('div', { class: 'stack-sm' }, h('h2', {}, 'Enter the PIN'),
      h('p', { class: 'muted' }, 'The person who shared this link set a PIN. Ask them for it.')),
    h('label', { class: 'sr-only', for: 'pin' }, 'PIN'), input, error, submit);
    return form;
  }

  // --- Uploading -------------------------------------------------------------

  const queue = [];
  let queueNode = null;
  let running = 0;
  const PARALLEL = 3;

  let retention = '';
  function expiryChoice() { return retention; }

  function uploader() {
    const { share } = state;
    const fileInput = h('input', { type: 'file', multiple: true, hidden: true, onchange: (event) => { enqueue([...event.target.files]); event.target.value = ''; } });
    const folderInput = h('input', { type: 'file', multiple: true, hidden: true, webkitdirectory: true, onchange: (event) => { enqueue([...event.target.files]); event.target.value = ''; } });
    folderInput.setAttribute('webkitdirectory', '');

    const plural = { image: 'images', video: 'videos', audio: 'audio', document: 'documents', archive: 'archives' };
    const groups = (share.allowed_file_types || 'any').split(',').map((group) => plural[group.trim()] || group.trim());
    const types = share.allowed_file_types && share.allowed_file_types !== 'any'
      ? h('span', { class: 'muted small' }, 'Accepts ' + new Intl.ListFormat('en').format(groups)) : null;
    const durations = [['', 'Keep files'], ['1', 'Delete after 1 hour'], ['24', 'Delete after 1 day'],
      ['168', 'Delete after 7 days'], ['720', 'Delete after 30 days']];
    const expiry = h('button', { type: 'button', class: 'expiry', title: 'Change expiry' });
    function updateExpiry() {
      expiry.hidden = !retention;
      expiry.replaceChildren(icon('clock'), durations.find(([value]) => value === retention)[1]);
    }
    function chooseExpiry() {
      const field = h('select', { class: 'input', 'aria-label': 'Delete new uploads' },
        durations.map(([value, name]) => h('option', { value, selected: value === retention }, name)));
      const dialog = buildDialog({
        title: 'New uploads', size: 'dialog-sm',
        body: h('label', { class: 'field' }, 'Auto-delete in this tab', field),
        footer: h('button', { class: 'btn btn-primary', type: 'button', onclick: () => {
          retention = field.value;
          updateExpiry();
          dialog.close();
        } }, 'Done'),
      });
    }
    updateExpiry();
    expiry.onclick = chooseExpiry;
    const more = h('button', { type: 'button', class: 'btn btn-primary', 'data-menu': true,
      title: 'More ways to add', 'aria-label': 'More ways to add',
      onclick: event => showMenu(event.currentTarget, [
        { label: 'Upload folder', icon: 'folder-up', onSelect: () => folderInput.click() },
        { label: 'Write a note', icon: 'note', onSelect: () => noteDialog() },
        { label: 'Add a link', icon: 'link', onSelect: () => linkDialog() },
        'divider', { label: 'Auto-delete', icon: 'clock', onSelect: chooseExpiry },
      ]),
    }, icon('chevron-down'));
    const upload = h('button', { class: 'btn btn-primary', type: 'button', onclick: () => fileInput.click() },
      icon('upload'), 'Upload');
    $('#add-items').append(upload, more, fileInput, folderInput);
    queueNode = h('div', { class: 'panel queue', id: 'queue', hidden: queue.length === 0 });
    for (const entry of queue) queueNode.append(entry.node);
    return h('div', { class: 'add-status' }, types, expiry, queueNode);
  }

  function enqueue(files, paths = null) {
    if (!state.access?.can_upload) {
      toast('This share does not accept uploads', 'error');
      return;
    }
    files.forEach((file, index) => {
      const relativePath = (paths && paths[index]) || file.webkitRelativePath || '';
      const entry = { file, relativePath, retention, status: 'queued', xhr: null };
      entry.bar = h('i');
      entry.stateNode = h('span', { class: 'state' }, 'Waiting');
      entry.action = h('button', { class: 'icon-btn', type: 'button', 'aria-label': 'Cancel upload', onclick: () => cancel(entry) }, icon('x'));
      entry.node = h('div', { class: 'queue-item', dataset: { kind: 'file' } },
        h('span', { class: 'kind-badge' }, icon('file')),
        h('div', { class: 'truncate' }, h('strong', {}, file.name),
          h('span', { class: 'faint small' }, ` ${formatBytes(file.size)}${relativePath.includes('/') ? ` in ${relativePath.split('/').slice(0, -1).join('/')}` : ''}`)),
        entry.stateNode, entry.action,
        h('div', { class: 'meter' }, entry.bar));
      queue.push(entry);
      queueNode?.append(entry.node);
    });
    if (queueNode) queueNode.hidden = queue.length === 0;
    pump();
  }

  function cancel(entry) {
    if (entry.status === 'uploading') entry.xhr?.abort();
    if (entry.status === 'queued' || entry.status === 'uploading') finish(entry, 'failed', 'Cancelled');
    else { entry.node.remove(); queue.splice(queue.indexOf(entry), 1); if (queueNode) queueNode.hidden = queue.length === 0; }
  }

  function finish(entry, status, message) {
    entry.status = status;
    entry.node.classList.toggle('is-done', status === 'done');
    entry.node.classList.toggle('is-failed', status === 'failed');
    entry.stateNode.textContent = message;
    entry.bar.style.width = status === 'done' ? '100%' : entry.bar.style.width;
    entry.action.setAttribute('aria-label', 'Remove from list');
    if (status === 'failed' && message !== 'Cancelled') {
      const retry = h('button', { type: 'button', class: 'retry', onclick: () => {
        retry.remove();
        entry.node.classList.remove('is-failed');
        entry.status = 'queued';
        entry.action.setAttribute('aria-label', 'Cancel upload');
        entry.stateNode.textContent = 'Waiting';
        pump();
      } }, 'Retry');
      entry.stateNode.append(' ', retry);
    }
  }

  function pump() {
    while (running < PARALLEL) {
      const entry = queue.find((item) => item.status === 'queued');
      if (!entry) break;
      start(entry);
    }
    if (running === 0 && queue.some((item) => item.status === 'done')) {
      load({ force: true });
      const done = queue.filter((item) => item.status === 'done').length;
      const failed = queue.filter((item) => item.status === 'failed').length;
      if (!queue.some((item) => item.status === 'queued')) {
        toast(failed ? `${done} uploaded, ${failed} failed` : `${done} uploaded`, failed ? 'error' : 'info');
        // In a drop box the list is the visitor's only receipt, so keep it.
        if (state.access.can_view) {
          for (const item of queue.filter((candidate) => candidate.status === 'done')) cancel(item);
        }
      }
    }
  }

  function start(entry) {
    running += 1;
    entry.status = 'uploading';
    entry.stateNode.textContent = '0%';
    const form = new FormData();
    form.append('type', 'file');
    form.append('file', entry.file, entry.file.name);
    if (entry.relativePath) form.append('relative_path', entry.relativePath);
    if (entry.retention) form.append('expires_hours', entry.retention);

    const xhr = new XMLHttpRequest();
    entry.xhr = xhr;
    xhr.open('POST', `${base}/upload`);
    xhr.responseType = 'json';
    xhr.setRequestHeader('Accept', 'application/json');
    xhr.upload.onprogress = (event) => {
      if (!event.lengthComputable) return;
      const percent = Math.round((event.loaded / event.total) * 100);
      entry.bar.style.width = `${percent}%`;
      entry.stateNode.textContent = percent >= 100 ? 'Saving…' : `${percent}%`;
    };
    const settle = (status, message) => {
      if (entry.status === 'uploading') finish(entry, status, message);
      running -= 1;
      pump();
    };
    xhr.onload = () => {
      const data = xhr.response;
      if (xhr.status >= 200 && xhr.status < 300 && data?.success) settle('done', 'Uploaded');
      else settle('failed', data?.error || (xhr.status === 413 ? 'Too large' : `Failed (${xhr.status})`));
    };
    xhr.onerror = () => settle('failed', 'Connection lost');
    xhr.onabort = () => settle('failed', 'Cancelled');
    xhr.send(form);
  }

  async function saveSnippet(fields) {
    const form = new FormData();
    for (const [key, value] of Object.entries(fields)) if (value) form.append(key, value);
    if (expiryChoice()) form.append('expires_hours', expiryChoice());
    await api(`${base}/upload`, { body: form });
    await load({ force: true });
  }

  function snippetDialog({ title, fields, submitLabel, build }) {
    const error = h('p', { class: 'alert alert-error', role: 'alert', hidden: true });
    const submit = h('button', { class: 'btn btn-primary', type: 'submit' }, submitLabel);
    const form = h('form', { class: 'stack' }, ...fields, error,
      h('div', { class: 'row' }, h('span', { class: 'spacer' }), h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Cancel'), submit));
    const dialog = buildDialog({ title, body: form });
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      submit.disabled = true;
      try {
        await saveSnippet(build());
        dialog.close();
        toast('Saved');
      } catch (cause) {
        error.textContent = cause.message;
        error.hidden = false;
      } finally { submit.disabled = false; }
    });
    return dialog;
  }

  function noteDialog(text = '') {
    const titleInput = h('input', { class: 'input', id: 'note-title', maxLength: 120, placeholder: 'Optional' });
    const textInput = h('textarea', { class: 'input', id: 'note-text', required: true, rows: 9, value: text });
    snippetDialog({
      title: 'Write a note',
      submitLabel: 'Save note',
      fields: [
        h('div', { class: 'field' }, h('label', { for: 'note-text' }, 'Text'), textInput),
        h('div', { class: 'field' }, h('label', { for: 'note-title' }, 'Title'), titleInput),
      ],
      build: () => ({ type: 'text', text: textInput.value, title: titleInput.value }),
    });
  }

  function linkDialog(url = '') {
    const urlInput = h('input', { class: 'input', id: 'link-url', type: 'url', required: true, placeholder: 'https://', value: url });
    const titleInput = h('input', { class: 'input', id: 'link-title', maxLength: 120, placeholder: 'Optional' });
    snippetDialog({
      title: 'Add a link',
      submitLabel: 'Save link',
      fields: [
        h('div', { class: 'field' }, h('label', { for: 'link-url' }, 'Address'), urlInput),
        h('div', { class: 'field' }, h('label', { for: 'link-title' }, 'Title'), titleInput),
      ],
      build: () => ({ type: 'url', url: urlInput.value.trim(), title: titleInput.value }),
    });
  }

  // Drag and drop anywhere, keeping folder structure where the browser allows.
  let dragDepth = 0;
  const hasFiles = (event) => [...(event.dataTransfer?.types || [])].includes('Files');

  on(window, 'dragenter', (event) => {
    if (!hasFiles(event) || !state.access?.can_upload) return;
    event.preventDefault();
    dragDepth += 1;
    document.body.classList.add('is-dragging');
  });
  on(window, 'dragover', (event) => { if (hasFiles(event)) event.preventDefault(); });
  on(window, 'dragleave', () => {
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) document.body.classList.remove('is-dragging');
  });
  on(window, 'drop', async (event) => {
    if (!hasFiles(event)) return;
    event.preventDefault();
    dragDepth = 0;
    document.body.classList.remove('is-dragging');
    if (!state.access?.can_upload) return;
    try {
      const entries = await droppedFiles(event.dataTransfer);
      if (signal.aborted) return;
      enqueue(entries.map(entry => entry.file), entries.map(entry => entry.path));
    } catch { toast('Could not read the folder. Use the folder picker instead.', 'error'); }
  });

  on(document, 'paste', (event) => {
    if ($('dialog[open]') || !state.access?.can_upload || event.target.closest('input, textarea, [contenteditable]')) return;
    const files = [...(event.clipboardData?.files || [])];
    if (files.length) { event.preventDefault(); enqueue(files); return; }
    const text = event.clipboardData?.getData('text/plain')?.trim();
    if (!text) return;
    event.preventDefault();
    if (/^https?:\/\/\S+$/i.test(text)) linkDialog(text); else noteDialog(text);
  });

  // --- Browsing --------------------------------------------------------------

  function browserSkeleton() {
    const search = h('input', {
      class: 'input', type: 'search', placeholder: 'Search this share', 'aria-label': 'Search this share',
      value: state.query, oninput: (event) => { state.query = event.target.value; renderBrowser(); },
    });
    const kind = h('select', { class: 'input', 'aria-label': 'Filter by type', onchange: (event) => { state.kind = event.target.value; renderBrowser(); } },
      KIND_FILTERS.map(([value, label]) => h('option', { value, selected: value === state.kind }, label)));
    const sort = h('select', { class: 'input', 'aria-label': 'Sort', onchange: (event) => { state.sort = event.target.value; writePref('sort', state.sort); renderBrowser(); } },
      [['newest', 'Newest first'], ['oldest', 'Oldest first'], ['name', 'Name'], ['size', 'Largest first']]
        .map(([value, label]) => h('option', { value, selected: value === state.sort }, label)));
    const view = h('button', { type: 'button', class: 'tool', id: 'view-toggle' },
      icon('grid', 'view-grid'), icon('list', 'view-list'));
    view.onclick = () => {
      state.view = state.view === 'grid' ? 'list' : 'grid';
      writePref('view', state.view);
      renderBrowser();
    };
    const filters = h('div', { class: 'refine', id: 'filters', hidden: true },
      h('label', { class: 'field', id: 'tool-kind' }, 'Type', kind), h('label', { class: 'field' }, 'Sort by', sort));
    const filter = h('button', { type: 'button', class: 'tool', id: 'share-filter', 'aria-expanded': 'false',
      title: 'Filters and sorting', 'aria-label': 'Filters and sorting', 'aria-controls': 'filters',
      onclick: () => {
        filters.hidden = !filters.hidden;
        filter.setAttribute('aria-expanded', String(!filters.hidden));
      },
    }, icon('sliders'));
    const download = h('button', { class: 'btn', type: 'button', id: 'download-all',
      onclick: () => downloadZip(downloadItems()) }, icon('download'), h('span', {}, 'Download all'));
    if (!state.access.can_upload) {
      download.classList.add('btn-primary');
      $('#add-items').append(download);
    }
    return h('section', { class: 'browser', id: 'browser' },
      h('div', { class: 'tools' },
        h('div', { class: 'search', id: 'tool-search' }, icon('search'), search), filter, view,
        state.access.can_upload && download),
      filters,
      h('nav', { class: 'crumbs', id: 'crumbs', 'aria-label': 'Folders' }),
      h('div', { id: 'items' }));
  }

  /** Uploads shown right now (search flattens folders). */
  function visibleItems() {
    const kinds = KIND_FILTERS.find(([value]) => value === state.kind)?.[2];
    const query = state.query.trim().toLowerCase();
    const flat = query !== '' || state.kind !== 'all';
    const items = state.uploads.filter(item => {
      if (!flat) return item.folder === state.folder;
      if (kinds && !kinds.includes(item.kind)) return false;
      return !query || `${item.name} ${item.folder} ${item.text || ''}`.toLowerCase().includes(query);
    });
    return items.sort(SORTS[state.sort] || SORTS.newest);
  }

  // Search already flattens the tree. Otherwise include all descendants of the current folder.
  function downloadItems() {
    if (state.query.trim() || state.kind !== 'all') return shownItems;
    if (!state.folder) return state.uploads;
    return state.uploads.filter(item => item.folder === state.folder || item.folder.startsWith(state.folder + '/'));
  }

  function visibleFolders() {
    if (state.query.trim() !== '' || state.kind !== 'all') return [];
    const prefix = state.folder ? `${state.folder}/` : '';
    const folders = new Map();
    for (const item of state.uploads) {
      if (!item.folder || !(`${item.folder}/`).startsWith(prefix) || item.folder === state.folder) continue;
      const name = item.folder.slice(prefix.length).split('/')[0];
      const entry = folders.get(name) || { name, path: prefix + name, count: 0, size: 0 };
      entry.count += 1;
      entry.size += item.size;
      folders.set(name, entry);
    }
    return [...folders.values()].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
  }

  function renderBrowser() {
    if (signal.aborted) return;
    const host = $('#items');
    if (!host) return;
    const finish = capture(host);
    if (state.folder && !state.uploads.some((item) => item.folder === state.folder || item.folder.startsWith(`${state.folder}/`))) {
      state.folder = '';
    }
    renderCrumbs();
    const total = state.uploads.length;
    const compact = total < 2 && !state.query && state.kind === 'all' && !state.uploads[0]?.folder;
    $('.browser .tools').hidden = compact;
    $('#filters').hidden = compact || $('#share-filter').getAttribute('aria-expanded') !== 'true';
    $('#share-filter').classList.toggle('applied', state.kind !== 'all' || state.sort !== 'newest');
    const list = state.view === 'list';
    setViewButton($('#view-toggle'), list ? 'list' : 'grid');
    const folders = visibleFolders();
    const items = visibleItems();
    shownItems = items;
    const download = $('#download-all');
    const batch = downloadItems();
    download.hidden = !batch.some(item => item.type === 'file');
    const label = batch.length === 1 ? 'Download' : state.query.trim() || state.kind !== 'all' ? 'Download results' : state.folder ? 'Download folder' : 'Download all';
    download.lastChild.textContent = label;
    download.title = label;
    download.setAttribute('aria-label', label);
    const shown = new Set(items.map(item => item.id));
    for (const id of state.selected) if (!shown.has(id)) state.selected.delete(id);

    if (!folders.length && !items.length) {
      itemNodes.clear();
      const searching = state.query.trim() !== '' || state.kind !== 'all';
      host.replaceChildren(h('div', { class: 'panel empty' }, icon(searching ? 'search' : 'inbox'),
        h('h2', {}, searching ? 'Nothing matches' : 'Nothing here yet'),
        h('p', {}, searching ? 'Try another word or clear the filter.'
          : state.access.can_upload ? 'Drop files here or choose Upload.' : 'The owner has not added anything.')));
    } else {
      const selector = list ? 'tbody' : '.tiles';
      if (!$(selector, host)) {
        itemNodes.clear();
        host.replaceChildren(list ? listView() : h('div', { class: 'tiles' }));
      }
      // Only reuse visible items from this response. Fresh data gets fresh nodes.
      const create = list ? itemRow : itemTile;
      itemNodes = new Map(items.map(item => [item, itemNodes.get(item) || create(item)]));
      const dirs = folders.map(list ? folderRow : folderTile);
      syncRows($(selector, host), [...dirs, ...itemNodes.values()]);
    }
    renderSelectionBar();
    finish();
  }

  function renderCrumbs() {
    const crumbs = $('#crumbs');
    crumbs.hidden = !state.folder || state.query.trim() !== '' || state.kind !== 'all';
    if (crumbs.hidden) return;
    const parts = state.folder ? state.folder.split('/') : [];
    const nodes = [h('button', { type: 'button', 'aria-current': parts.length ? null : 'page', onclick: () => openFolder('') }, 'All files')];
    parts.forEach((part, index) => {
      const path = parts.slice(0, index + 1).join('/');
      nodes.push(icon('chevron-right'), h('button', { type: 'button', 'aria-current': index === parts.length - 1 ? 'page' : null, onclick: () => openFolder(path) }, part));
    });
    crumbs.replaceChildren(...nodes);
  }

  function openFolder(path) {
    state.folder = path;
    renderBrowser();
  }

  function extensionOf(name) {
    const match = /\.([a-z0-9]{1,5})$/i.exec(name);
    return match ? match[1].toUpperCase() : '';
  }

  function metaLine(item) {
    return itemInfo(item) + ', ' + relativeTime(item.uploaded_at);
  }

  function art(item) {
    if (state.access.limited || item.thumb_url) return thumbnail(item);
    if (item.kind === 'note' || item.kind === 'link') return h('div', { class: 'snippet' }, item.text || '');
    const ext = extensionOf(item.name);
    return [thumbnail(item), ext ? h('span', { class: 'ext' }, ext) : null];
  }

  function activate(node, handler) {
    node.tabIndex = 0;
    node.setAttribute('role', 'button');
    node.addEventListener('click', (event) => { if (!event.target.closest('button, a, input, label')) handler(event); });
    node.addEventListener('keydown', (event) => {
      if ((event.key === 'Enter' || event.key === ' ') && event.target === node) { event.preventDefault(); handler(event); }
    });
    return node;
  }

  function checkbox(item) {
    return h('input', {
      type: 'checkbox', checked: state.selected.has(item.id), 'aria-label': `Select ${item.name}`,
      onchange: (event) => {
        if (event.target.checked) state.selected.add(item.id); else state.selected.delete(item.id);
        event.target.closest('.tile, tr')?.classList.toggle('is-selected', event.target.checked);
        renderSelectionBar();
      },
    });
  }

  function moreButton(item, className = 'icon-btn') {
    return h('button', {
      class: className, type: 'button', 'data-menu': true, 'aria-label': `Actions for ${item.name}`,
      onclick: (event) => { event.stopPropagation(); showMenu(event.currentTarget, menuFor(item)); },
    }, icon('more'));
  }

  function itemTile(item) {
    const tile = h('div', { class: `tile ${state.selected.has(item.id) ? 'is-selected' : ''}`, dataset: { kind: item.kind, motion: item.id }, title: item.name },
      h('label', { class: 'tile-check' }, checkbox(item)),
      moreButton(item, 'icon-btn tile-more'),
      h('div', { class: 'tile-art' }, art(item)),
      h('div', { class: 'tile-body' },
        h('div', { class: 'tile-name truncate' }, item.name),
        h('div', { class: 'tile-meta truncate' }, metaLine(item) + (item.folder && item.folder !== state.folder ? `, in ${item.folder}` : ''))));
    return activate(tile, () => open(item));
  }

  function folderTile(folder) {
    const tile = h('div', { class: 'tile', dataset: { kind: 'folder', motion: 'dir-' + folder.path }, title: folder.name },
      h('div', { class: 'tile-art' }, icon('folder')),
      h('div', { class: 'tile-body' },
        h('div', { class: 'tile-name truncate' }, folder.name),
        h('div', { class: 'tile-meta' }, folderInfo(folder))));
    return activate(tile, () => openFolder(folder.path));
  }

  function folderInfo(folder) {
    return `${folder.count} ${folder.count === 1 ? 'item' : 'items'}, ${formatBytes(folder.size)}`;
  }

  function listView() {
    const selectAll = h('input', {
      type: 'checkbox', 'aria-label': 'Select all',
      onchange: (event) => selectShown(event.target.checked),
    });
    return h('div', { class: 'panel table-wrap' }, h('table', { class: 'table' },
      h('thead', {}, h('tr', {},
        h('th', { class: 'col-check' }, h('label', {}, selectAll)), h('th', {}, 'Name'),
        h('th', { class: 'col-num wide-only' }, 'Size'), h('th', { class: 'col-date wide-only' }, 'Added'),
        h('th', { class: 'col-actions' }, h('span', { class: 'sr-only' }, 'Actions')))),
      h('tbody')));
  }

  function folderRow(folder) {
    return activate(h('tr', { dataset: { kind: 'folder', motion: 'dir-' + folder.path } },
      h('td', { class: 'col-check' }),
      h('td', {}, h('div', { class: 'cell-main' }, h('span', { class: 'kind-badge' }, icon('folder')),
        h('div', {}, h('div', { class: 'name truncate', title: folder.name }, folder.name),
          h('div', { class: 'mobile-share truncate' }, folderInfo(folder))))),
      h('td', { class: 'col-num wide-only' }, formatBytes(folder.size)),
      h('td', { class: 'faint wide-only' }, folder.count === 1 ? '1 item' : `${folder.count} items`),
      h('td', { class: 'col-actions' })), () => openFolder(folder.path));
  }

  function itemRow(item) {
    return activate(h('tr', { class: state.selected.has(item.id) ? 'is-selected' : '', dataset: { kind: item.kind, motion: item.id } },
      h('td', { class: 'col-check' }, h('label', {}, checkbox(item))),
      h('td', {}, h('div', { class: 'cell-main' },
        h('span', { class: 'kind-badge' }, thumbnail(item)),
        h('div', {}, h('div', { class: 'name truncate', title: item.name }, item.name),
          h('div', { class: 'mobile-share truncate' }, metaLine(item)),
          item.folder && item.folder !== state.folder ? h('div', { class: 'faint small truncate' }, item.folder) : null))),
      h('td', { class: 'col-num wide-only' }, item.type === 'file' ? formatBytes(item.size) : ''),
      h('td', { class: 'faint wide-only', title: formatDate(item.uploaded_at) }, relativeTime(item.uploaded_at)),
      h('td', { class: 'col-actions' },
        h('a', { class: 'icon-btn', href: item.download_url, download: '', 'aria-label': `Download ${item.name}` }, icon('download')),
        moreButton(item))), () => open(item));
  }

  // --- Item actions ----------------------------------------------------------

  function absolute(path) {
    return new URL(path, window.location.origin).href;
  }

  function open(item) {
    if (item.kind === 'link' && !state.access.limited) {
      if (item.href) window.open(item.href, '_blank', 'noopener,noreferrer');
      else toast('This link is not a web address and cannot be opened', 'error');
      return;
    }
    openViewer(item);
  }

  function menuFor(item) {
    const { owner, limited } = state.access;
    const items = [];
    if (item.kind === 'link' && !limited) {
      if (item.href) items.push({ label: 'Open link', icon: 'external', onSelect: () => open(item) });
      items.push({ label: 'Copy address', icon: 'copy', onSelect: () => copyText(item.text, 'Address copied') });
    } else {
      if (!limited) items.push({ label: 'Preview', icon: 'eye', onSelect: () => openViewer(item) });
      if (item.open_url) items.push({ label: 'Open page in new tab', icon: 'external', href: item.open_url, newTab: true });
      if (item.kind === 'note' && !limited) items.push({ label: 'Copy text', icon: 'copy', onSelect: () => copyNote(item) });
      items.push({ label: 'Download', icon: 'download', href: item.download_url, download: true });
      if (item.type === 'file') items.push({ label: 'Copy download link', icon: 'link', onSelect: () => copyText(absolute(item.download_url), 'Link copied') });
    }
    if (owner) {
      items.push('divider',
        { label: 'Rename', icon: 'pencil', onSelect: () => rename(item) },
        { label: item.expires_at ? `Expires ${relativeTime(item.expires_at)}` : 'Set expiry', icon: 'clock', onSelect: () => setExpiry(item) });
      if (item.kind === 'html') {
        items.push({ label: item.trusted ? 'Sandbox this page again' : 'Run without sandbox', icon: 'shield', onSelect: () => toggleTrust(item) });
      }
      items.push({ label: 'Delete', icon: 'trash', danger: true, onSelect: () => removeItems([item]) });
    }
    return items;
  }

  async function copyNote(item) {
    try {
      const response = await fetch(item.inline_url, { credentials: 'same-origin' });
      if (!response.ok || response.redirected) throw new Error();
      copyText(await response.text(), 'Text copied');
    } catch (cause) { toast('Could not load the note', 'error'); }
  }

  async function edit(item, changes, message) {
    try {
      await api(`/admin/upload/${item.id}/edit`, { json: changes });
      toast(message);
      await load({ force: true });
    } catch (error) { toast(error.message, 'error'); }
  }

  async function rename(item) {
    const name = await promptDialog({ title: 'Rename', label: 'Name', value: item.type === 'file' || item.name !== item.text ? item.name : '' });
    if (name !== null && name.trim()) edit(item, { name: name.trim() }, 'Renamed');
  }

  async function setExpiry(item) {
    const value = await promptDialog({
      title: 'Delete automatically', label: 'Delete on', type: 'datetime-local', confirm: 'Save',
      value: toLocalInput(item.expires_at), hint: 'Leave empty to keep it until you delete it.',
    });
    if (value !== null) edit(item, { expires_at: fromLocalInput(value) }, value ? 'Expiry set' : 'Expiry removed');
  }

  async function toggleTrust(item) {
    if (item.trusted) { edit(item, { trusted: false }, 'Sandboxed again'); return; }
    if (state.share.allow_upload && !state.share.admin_only) {
      toast('Turn off visitor uploads in Settings first: pages only run unsandboxed where visitors cannot add files.', 'error');
      return;
    }
    const yes = await confirmDialog({
      title: 'Run this page without the sandbox?',
      message: 'Its scripts will run as this site and could act as you while you are signed in. Only do this for pages you wrote or trust completely.',
      confirm: 'Run unsandboxed', danger: true,
    });
    if (yes) edit(item, { trusted: true }, 'Sandbox removed for this page');
  }

  async function removeItems(items) {
    const yes = await confirmDialog({
      title: items.length === 1 ? `Delete "${items[0].name}"?` : `Delete ${items.length} items?`,
      message: 'This cannot be undone.', confirm: 'Delete', danger: true,
    });
    if (!yes) return;
    try {
      await api('/admin/uploads/delete', { json: { upload_ids: items.map((item) => item.id) } });
      if (signal.aborted) return;
      await removeRows($('#items'), items.map(item => item.id));
      toast(items.length === 1 ? 'Deleted' : `${items.length} items deleted`);
      state.selected.clear();
      await load({ force: true });
    } catch (error) { toast(error.message, 'error'); }
  }

  async function downloadZip(items) {
    if (!items.length) return;
    if (items.length > 5000) { toast('Download up to 5,000 items at a time.', 'error'); return; }
    if (items.length === 1 && items[0].type === 'file') { window.location.href = items[0].download_url; return; }
    toast('Preparing the zip…');
    try {
      const response = await fetch(`${base}/download-batch`, {
        method: 'POST', credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ upload_ids: items.map((item) => item.id) }),
      });
      if (!response.ok) {
        const data = await response.json().catch(() => null);
        throw new Error(data?.error || 'The zip could not be created');
      }
      const url = URL.createObjectURL(await response.blob());
      const anchor = h('a', { href: url, download: `${code}.zip` });
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    } catch (error) { toast(error.message, 'error'); }
  }

  let selectionBar = null;

  function selectShown(checked) {
    state.selected.clear();
    if (checked) for (const item of shownItems) state.selected.add(item.id);
    for (const input of $$('#items tbody input, #items .tile-check input')) {
      input.checked = checked;
      input.closest('.tile, tr').classList.toggle('is-selected', checked);
    }
    renderSelectionBar();
  }

  function renderSelectionBar() {
    const count = state.selected.size;
    root.classList.toggle('has-selection', count > 0);
    const all = $('#items thead input');
    if (all) syncSelectAll(all, count, shownItems.length);
    if (!count) {
      selectionBar?.remove();
      selectionBar = null;
      return;
    }
    if (!selectionBar) {
      const chosen = () => state.uploads.filter(item => state.selected.has(item.id));
      selectionBar = h('div', { class: 'selection-bar', role: 'toolbar', 'aria-label': 'Selection' },
        h('span'),
        h('button', { class: 'btn btn-sm', type: 'button', onclick: () => downloadZip(chosen()) }, icon('download'), 'Download'),
        state.access.owner && h('button', { class: 'btn btn-sm', type: 'button', onclick: () => removeItems(chosen()) }, icon('trash'), 'Delete'),
        h('button', { class: 'icon-btn', type: 'button', 'aria-label': 'Clear selection', onclick: () => selectShown(false) }, icon('x')));
      root.append(selectionBar);
    }
    $('span', selectionBar).textContent = `${count} selected`;
  }

  const openViewer = createViewer(() => state.access.limited ? shownItems : shownItems.filter(item => item.kind !== 'link'), copyNote, metaLine);

  // --- Sharing ---------------------------------------------------------------

  function shareUrl() {
    return state.share?.url || window.location.href.split(/[?#]/)[0];
  }

  $('#share-tag').addEventListener('click', () => copyText(shareUrl(), 'Link copied'));
  function showQr() {
    buildDialog({
      title: 'Scan to open',
      size: 'dialog-sm',
      body: h('div', { class: 'qr' },
        h('img', { src: `${base}/qr`, alt: 'QR code for this share', width: 220, height: 220 }),
        h('span', { class: 'tag' }, shareUrl().replace(/^https?:\/\//, '')),
        h('button', { class: 'btn', type: 'button', onclick: () => copyText(shareUrl(), 'Link copied') }, icon('copy'), 'Copy link')),
    });
  }

  // --- Start -----------------------------------------------------------------

  apply(JSON.parse($('#share-data').textContent), true);
  if (batch?.entries.length) {
    // Only the just-created share in the same authenticated workspace can receive a draft.
    if (state.access.owner && state.share.id === batch.id && state.access.can_upload) {
      enqueue(batch.entries.map(entry => entry.file), batch.entries.map(entry => entry.path));
    } else toast('No files sent. Reopen your share and try again.', 'error');
  }
  const busy = () => running > 0 || queue.some(item => item.status === 'queued');
  guard(busy);
  function poll() {
    if (document.visibilityState === 'visible' && !busy() && !$('dialog[open]')) load();
  }
  const timer = setInterval(poll, 15000);
  on(document, 'visibilitychange', poll);
  return () => {
    clearInterval(timer);
    const { query, folder, kind, selected } = state;
    Object.assign(memory, { query, folder, kind, selected });
  };
}
