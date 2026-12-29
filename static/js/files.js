// All files across shares: search, sort, bulk delete.
import {
  $, $$, api, buildDialog, compareNames, confirmDialog, copyText, formatBytes, formatDate,
  h, icon, itemInfo, promptDialog, relativeTime, showMenu, syncRows, syncSelectAll, thumbnail, toast,
} from './core.js';

import { capture, removeRows } from './motion.js';
import { createViewer } from './viewer.js';

export function files({ signal, memory, refresh, filterState, on, search, query }) {
  const dataNode = $('#files-data');
  const items = dataNode ? JSON.parse(dataNode.textContent) : [];
  const tbody = $('#files-table tbody');
  if (!tbody) return;
  const source = $('#file-source');
  const kind = $('#file-kind');
  const selected = new Set(memory.selected);
  // Rows belong to this visit only. Reuse them while searching and sorting.
  const rowCache = new Map();
  let shown = [];
  const preview = createViewer(() => shown, copyEntireText, item => item.share_code + ' · ' + itemInfo(item));
  kind.value = memory.kind || 'all';
  if ([...source.options].some(o => o.value === memory.source)) source.value = memory.source;

  let sortKey = memory.sortKey || 'uploaded_at';
  let descending = memory.descending ?? true;

  function visible() {
    const term = query();
    const kinds = kind.value;
    const allowed = kinds === 'all' ? null : kinds.split(',');
    const rows = items.filter((item) => {
      if (source.value && source.value !== item.share_code) return false;
      if (allowed && !allowed.includes(item.kind)) return false;
      if (!term) return true;
      return `${item.name} ${item.folder} ${item.share_code} ${item.share_name || ''} ${item.text || ''}`.toLowerCase().includes(term);
    });
    const direction = descending ? -1 : 1;
    return rows.sort((a, b) => {
      const left = sortKey === 'share_code' ? (a.share_name || a.share_code) : a[sortKey] ?? '';
      const right = sortKey === 'share_code' ? (b.share_name || b.share_code) : b[sortKey] ?? '';
      if (typeof left === 'number' && typeof right === 'number') return (left - right) * direction;
      return compareNames(left, right) * direction;
    });
  }

  function row(item) {
    const check = h('input', {
      type: 'checkbox', checked: selected.has(item.id), 'aria-label': `Select ${item.name}`,
      onchange: (event) => {
        if (event.target.checked) selected.add(item.id); else selected.delete(item.id);
        event.target.closest('tr').classList.toggle('is-selected', event.target.checked);
        syncSelection();
      },
    });
    const shareLink = `/${encodeURIComponent(item.share_code)}`;
    const open = () => preview(item);
    return h('tr', { onclick: event => { if (!event.target.closest('a, button, input, .col-check, .col-actions')) open(); }, class: selected.has(item.id) ? 'is-selected' : '', dataset: { kind: item.kind, motion: item.id } },
      h('td', { class: 'col-check' }, h('label', {}, check)),
      h('td', {}, h('div', { class: 'cell-main' },
        h('span', { class: 'kind-badge' }, thumbnail(item)),
        h('div', {},
          h('button', { type: 'button', class: 'name truncate', title: item.name, onclick: open }, item.name),
          h('a', { class: 'mobile-share truncate', href: shareLink }, (item.share_name || '/' + item.share_code) + ' · ' + itemInfo(item)),
          h('div', { class: 'faint small truncate' },
            [item.folder, item.expired ? 'expired' : item.expires_at ? `deletes ${relativeTime(item.expires_at)}` : ''].filter(Boolean).join(', '))))),
      h('td', {}, h('a', { class: 'tag', href: shareLink, title: item.share_name || '' }, item.share_name || item.share_code)),
      h('td', { class: 'col-num wide-only' }, item.type === 'file' ? formatBytes(item.size) : ''),
      h('td', { class: 'faint wide-only', title: formatDate(item.uploaded_at) }, relativeTime(item.uploaded_at)),
      h('td', { class: 'col-actions' },
        h('a', { class: 'icon-btn', href: item.download_url, download: '', 'aria-label': `Download ${item.name}`, title: 'Download' }, icon('download')),
        h('button', { class: 'icon-btn', type: 'button', 'data-menu': true, 'aria-label': `Actions for ${item.name}`, onclick: (event) => showMenu(event.currentTarget, menuFor(item)) }, icon('more'))));
  }

  function menuFor(item) {
    return [
      { label: 'Download', icon: 'download', href: item.download_url, download: true },
      { label: 'Open share', icon: 'external', href: `/${encodeURIComponent(item.share_code)}` },
      item.type === 'file'
        ? { label: 'Copy download link', icon: 'link', onSelect: () => copyText(new URL(item.download_url, window.location.origin).href, 'Link copied') }
        : { label: 'Copy text', icon: 'copy', onSelect: () => copyEntireText(item) },
      { label: 'Move to share', icon: 'move', onSelect: () => move([item]) },
      { label: 'Rename', icon: 'pencil', onSelect: () => rename(item) },
      'divider',
      { label: 'Delete', icon: 'trash', danger: true, onSelect: () => remove([item]) },
    ];
  }

  async function copyEntireText(item) {
    if (item.type !== 'text') return copyText(item.text || '', 'Copied');
    try {
      const response = await fetch(item.inline_url);
      if (!response.ok || response.redirected) throw new Error('Open the share to read this note.');
      await copyText(await response.text());
    } catch (error) { toast(error.message, 'error'); }
  }

  async function rename(item) {
    const name = await promptDialog({ title: 'Rename', label: 'Name', value: item.name });
    if (name === null || !name.trim()) return;
    try {
      const { upload } = await api(`/admin/upload/${item.id}/edit`, { json: { name: name.trim() } });
      if (signal.aborted) return;
      // Changing the extension may also remove the thumbnail or the HTML preview.
      items[items.indexOf(item)] = { ...upload, share_code: item.share_code,
        share_name: item.share_name, expired: item.expired };
      rowCache.delete(item.id);
      render();
      toast('Renamed');
    } catch (error) { toast(error.message, 'error'); }
  }

  async function remove(list) {
    const yes = await confirmDialog({
      title: list.length === 1 ? `Delete "${list[0].name}"?` : `Delete ${list.length} items?`,
      message: 'This cannot be undone.', confirm: 'Delete', danger: true,
    });
    if (!yes) return;
    try {
      const ids = list.map((item) => item.id);
      await api('/admin/uploads/delete', { json: { upload_ids: ids } });
      selected.clear();
      await removeRows(tbody, ids);
      refresh(ids.length === 1 ? 'Deleted' : `${ids.length} items deleted`);
    } catch (error) { toast(error.message, 'error'); }
  }

  function move(list) {
    const options = [...source.options].filter(o => o.value && list.some(item => item.share_code !== o.value));
    if (!options.length) return toast('Create another share first.');
    const select = h('select', { class: 'input', 'aria-label': 'Destination share' },
      h('option', { value: '', disabled: true, selected: true }, 'Choose a share…'),
      options.map(o => h('option', { value: o.dataset.id }, o.textContent + (o.textContent === '/' + o.value ? '' : ' · /' + o.value))));
    const submit = h('button', { class: 'btn btn-primary', type: 'button' }, icon('move'), 'Move');
    const dialog = buildDialog({
      title: 'Move ' + (list.length === 1 ? '1 item' : list.length + ' items'),
      body: h('div', { class: 'stack' }, h('label', { class: 'field' }, 'Destination share', select),
        h('p', { class: 'muted' }, 'Old links will stop working. The new share’s access rules will apply.'),
        list.some(item => item.trusted && item.kind === 'html') && h('p', { class: 'alert alert-warn' }, 'Moved HTML pages will run in a sandbox.')),
      footer: [h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Cancel'), submit],
    });
    submit.disabled = true;
    select.onchange = () => { submit.disabled = !select.value; };
    submit.onclick = async () => {
      submit.disabled = true;
      try {
        const result = await api('/admin/uploads/move', { json: { share_id: Number(select.value), upload_ids: list.map(i => i.id) } });
        selected.clear();
        dialog.close();
        refresh(result.moved === 1 ? '1 item moved' : result.moved + ' items moved');
      } catch (error) {
        submit.disabled = false;
        let feedback = $('[role=alert]', dialog);
        if (!feedback) {
          feedback = h('p', { class: 'alert alert-error', role: 'alert' });
          $('.dialog-body', dialog).append(feedback);
        }
        feedback.textContent = error.message;
      }
    };
  }

  function syncSelection() {
    $('.file-library .selection-bar').hidden = !selected.size;
    $('#file-count').textContent = selected.size + ' selected';
    for (const all of $$('#select-all, #grid-all')) syncSelectAll(all, selected.size, shown.length);
  }

  function render() {
    const finish = capture(tbody);
    shown = visible();
    const ids = new Set(shown.map(item => item.id));
    for (const id of selected) if (!ids.has(id)) selected.delete(id);
    const nodes = shown.map(item => {
      let node = rowCache.get(item.id);
      if (!node) {
        node = row(item);
        rowCache.set(item.id, node);
      }
      const checked = selected.has(item.id);
      if (node.classList.contains('is-selected') !== checked) {
        node.classList.toggle('is-selected', checked);
        $('input', node).checked = checked;
      }
      return node;
    });
    syncRows(tbody, nodes);
    $('#files-none').hidden = shown.length > 0;
    $('#files-table').hidden = shown.length === 0;
    for (const header of $$('#files-table th')) {
      const key = header.querySelector('[data-sort]')?.dataset.sort;
      if (key === sortKey) header.setAttribute('aria-sort', descending ? 'descending' : 'ascending');
      else header.removeAttribute('aria-sort');
    }
    $('#grid-order').value = sortKey + (descending ? '-desc' : '-asc');
    filterState(source.value !== '' || kind.value !== 'all' || sortKey !== 'uploaded_at' || !descending);
    const count = shown.length;
    const bytes = shown.reduce((sum, item) => sum + (item.type === 'file' ? item.size : 0), 0);
    const footer = $('.library-count');
    footer.hidden = !count;
    footer.textContent = count + (count === 1 ? ' item' : ' items') + (bytes ? ' · ' + formatBytes(bytes) : '');
    $('#results-count').textContent = '(' + count + ')';
    syncSelection();
    finish();
  }

  function bind() {
    source.addEventListener('change', render);
    $('#clear-filters').onclick = event => {
      search.value = source.value = '';
      kind.value = 'all';
      render();
      if (!event.detail) search.focus();
    };
    $('#clear-selection').onclick = () => { selected.clear(); render(); };
    $('#move-selected').onclick = () => move(items.filter(item => selected.has(item.id)));
    on(search, 'input', render);
    kind.addEventListener('change', render);
    $('#grid-order').onchange = event => {
      const [key, order] = event.target.value.split('-');
      sortKey = key;
      descending = order === 'desc';
      render();
    };
    for (const all of $$('#select-all, #grid-all')) all.addEventListener('change', (event) => {
      for (const item of shown) { if (event.target.checked) selected.add(item.id); else selected.delete(item.id); }
      render();
    });
    $('#delete-selected').addEventListener('click', () => remove(items.filter((item) => selected.has(item.id))));
    $('#files-table thead').addEventListener('click', (event) => {
      const button = event.target.closest('[data-sort]');
      if (!button) return;
      if (sortKey === button.dataset.sort) descending = !descending;
      else { sortKey = button.dataset.sort; descending = ['size', 'uploaded_at'].includes(sortKey); }
      render();
    });
    render();
  }

  const target = Number(new URLSearchParams(location.search).get('preview'));
  const item = items.find(item => item.id === target);
  if (item) {
    source.value = '';
    search.value = '';
    kind.value = 'all';
  }
  bind();
  if (target) {
    history.replaceState(history.state, '', location.pathname);
    if (item) preview(item);
    else toast('This file is no longer available.', 'error');
  }
  return () => Object.assign(memory, { kind: kind.value, source: source.value, selected, sortKey, descending });
}
