// Shares overview: create, edit, pause, delete, filter.
import { $, $$, api, buildDialog, compareNames, confirmDialog, copyText, h, icon, showMenu, toast } from './core.js';

import { capture, removeRows } from './motion.js';

export function dashboard(ctx) {
  const table = $('#shares-table');
  const openShareForm = ctx.editor;
  const { refresh, memory, on, search } = ctx;

  function showQr(row) {
    buildDialog({
      title: row.dataset.name || `Share ${row.dataset.code}`,
      size: 'dialog-sm',
      body: h('div', { class: 'qr' },
        h('img', { src: `/${encodeURIComponent(row.dataset.code)}/qr`, alt: 'QR code for this share', width: 220, height: 220 }),
        h('span', { class: 'tag' }, row.dataset.url.replace(/^https?:\/\//, '')),
        h('button', { class: 'btn', type: 'button', onclick: () => copyText(row.dataset.url, 'Link copied') }, icon('copy'), 'Copy link')),
    });
  }

  async function edit(row) {
    try {
      const { session } = await api(`/admin/session/${row.dataset.id}/get`);
      if (ctx.active()) openShareForm(session, () => refresh('Saved'));
    } catch (error) { toast(error.message, 'error'); }
  }

  async function toggle(row) {
    try {
      const result = await api(`/admin/session/${row.dataset.id}/toggle`, { method: 'POST' });
      refresh(result.is_active ? 'Share resumed' : 'Share paused');
    } catch (error) { toast(error.message, 'error'); }
  }

  async function remove(row) {
    const count = Number(row.dataset.items);
    const yes = await confirmDialog({
      title: `Delete share ${row.dataset.code}?`,
      message: count
        ? `This also deletes the ${count} ${count === 1 ? 'item' : 'items'} in it. This cannot be undone.`
        : 'The link stops working. This cannot be undone.',
      confirm: 'Delete share',
      danger: true,
    });
    if (!yes) return;
    try {
      await api(`/admin/session/${row.dataset.id}/delete`, { method: 'POST' });
      await removeRows(table, [row.dataset.id]);
      refresh('Share deleted');
    } catch (error) { toast(error.message, 'error'); }
  }

  table?.addEventListener('click', (event) => {
    const button = event.target.closest('[data-action]');
    if (!button) return;
    const row = button.closest('tr');
    const paused = row.dataset.state === 'paused';
    switch (button.dataset.action) {
      case 'star': toggleStar(row); break;
      case 'copy': copyText(row.dataset.url, 'Link copied'); break;
      case 'menu':
        showMenu(button, [
          { label: row.dataset.starred === '1' ? 'Unstar' : 'Star', icon: 'star', onSelect: () => toggleStar(row) },
          { label: 'QR code', icon: 'qr', onSelect: () => showQr(row) },
          { label: 'Settings', icon: 'settings', onSelect: () => edit(row) },
          { label: paused ? 'Resume' : 'Pause', icon: paused ? 'play' : 'pause', onSelect: () => toggle(row) },
          'divider',
          { label: 'Delete', icon: 'trash', danger: true, onSelect: () => remove(row) },
        ]);
        break;
      default:
    }
  });

  const rows = table ? $$('tbody tr', table) : [];
  const sort = $('#share-sort');
  const status = $('#share-filter');
  async function toggleStar(row) {
    const button = $('.star', row);
    button.disabled = true;
    try {
      const { starred } = await api('/admin/session/' + row.dataset.id + '/star', {
        json: { starred: row.dataset.starred !== '1' },
      });
      if (ctx.signal.aborted) return;
      row.dataset.starred = starred ? '1' : '0';
      button.hidden = !starred;
      render();
    } catch (error) { toast(error.message, 'error'); }
    finally { button.disabled = false; }
  }

  function render() {
    const finish = capture(table);
    const query = ctx.query();
    const filter = status.value;
    let shown = 0;
    for (const row of rows) {
      const data = row.dataset;
      const fav = data.starred === '1';
      const matches = filter === 'all' || (filter === 'starred' ? fav :
        filter === 'closed' ? data.state !== 'active' : data.state === filter);
      const hidden = !matches || (query !== '' && ![data.name, data.code, data.url].join(' ').toLowerCase().includes(query));
      if (row.hidden !== hidden) row.hidden = hidden;
      if (!hidden) shown += 1;
    }
    if (table.dataset.order !== sort.value) {
      const compare = {
        recent: (a, b) => b.created.localeCompare(a.created) || Number(b.id) - Number(a.id),
        name: (a, b) => compareNames(a.name, b.name),
        size: (a, b) => b.size - a.size,
        expires: (a, b) => (a.expires || 'z').localeCompare(b.expires || 'z'),
      }[sort.value];
      const ordered = [...rows].sort((a, b) => compare(a.dataset, b.dataset));
      $('tbody', table).append(...ordered);
      table.dataset.order = sort.value;
    }
    ctx.filterState(filter !== 'all' || sort.value !== 'recent');
    $('#shares-none').hidden = shown > 0;
    table.hidden = shown === 0;
    finish();
  }
  if (table) {
    sort.value = memory.sort || 'recent';
    status.value = memory.filter || 'all';
    on(search, 'input', render);
    sort.addEventListener('change', render);
    status.onchange = render;
    $('#clear-filters').onclick = event => {
      status.value = 'all';
      search.value = '';
      render();
      if (!event.detail) search.focus();
    };
    render();
    return () => Object.assign(memory, { filter: status.value, sort: sort.value });
  }
}
