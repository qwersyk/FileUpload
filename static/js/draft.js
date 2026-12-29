// Pick, drop and paste all stage the same draft. No file leaves the device
// until the owner confirms the access rules and creates a share.
import { $, afterClose, formatBytes, h, icon, toast } from './core.js';
import { capture } from './motion.js';
import { droppedFiles } from './transfer.js';

export function draft(ctx, edit) {
  const { signal, on } = ctx;
  const dialog = $('#share-dialog');
  const list = $('#draft-items');
  const title = $('#sf-name');
  let entries = [];
  let suggestion = '';
  let depth = 0;
  let reading = 0;
  let generation = 0;

  function draw() {
    const finish = capture(list);
    const first = entries[0];
    const next = first ? (first.path?.split('/')[0] || first.file.name).slice(0, title.maxLength) : '';
    if (!title.value || title.value === suggestion) title.value = next;
    suggestion = next;
    list.hidden = !entries.length;
    list.replaceChildren(...entries.map(({ file, path }, index) => {
      const name = path || file.name;
      return h('li', { dataset: { motion: name } },
        h('span', { class: 'truncate', title: name }, name),
        h('span', { class: 'faint' }, formatBytes(file.size)),
        h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + name,
          onclick: () => { entries.splice(index, 1); draw(); } }, icon('x')));
    }));
    finish();
  }

  function start(files = []) {
    if (signal.aborted || $('#share-form-submit').disabled) return;
    if (!dialog.open) {
      if ($('dialog[open]')) return;
      entries = [];
      suggestion = '';
      edit(null, share => ctx.openShare(share, entries));
    }
    if (!$('#draft').hidden) {
      entries.push(...files);
      draw();
    }
  }

  on($('[data-library-create]'), 'click', () => start());
  dialog.addEventListener('close', () => {
    generation++;
    entries = [];
    afterClose(dialog, () => list.replaceChildren());
  });
  for (const type of ['files', 'folder']) {
    const picker = $('#draft-' + type);
    const button = $('#pick-' + type);
    if (type === 'folder' && !('webkitdirectory' in picker)) button.hidden = true;
    button.onclick = () => picker.click();
    picker.onchange = () => {
      start([...picker.files].map(file => ({ file, path: file.webkitRelativePath })));
      picker.value = '';
    };
  }
  on(document, 'paste', e => {
    const files = [...(e.clipboardData?.files || [])];
    if (!files.length || e.target.closest('input[type=password], textarea, [contenteditable]')) return;
    e.preventDefault();
    start(files.map(file => ({ file })));
  });
  const drag = e => [...(e.dataTransfer?.types || [])].includes('Files');
  on(window, 'dragenter', e => {
    if (!drag(e)) return;
    depth++;
    if (!$('dialog[open]')) document.body.classList.add('is-dragging');
  });
  on(window, 'dragleave', () => {
    depth = Math.max(0, depth - 1);
    if (!depth) document.body.classList.remove('is-dragging');
  });
  on(window, 'dragover', e => { if (drag(e)) e.preventDefault(); });
  on(window, 'drop', async e => {
    if (!drag(e)) return;
    e.preventDefault();
    depth = 0;
    document.body.classList.remove('is-dragging');
    if ($('dialog[open]') && (!dialog.open || $('#draft').hidden)) return;
    const token = generation;
    const submit = $('#share-form-submit');
    if (submit.disabled && !reading) return;
    reading++;
    submit.disabled = true;
    try {
      const files = await droppedFiles(e.dataTransfer);
      if (token !== generation || signal.aborted) return;
      if (!files.length) toast('No files found', 'error');
      else {
        submit.disabled = false;
        start(files);
      }
    } catch { toast('Could not read the folder. Use Add folder instead.', 'error'); }
    finally { submit.disabled = --reading > 0; }
  });
}
