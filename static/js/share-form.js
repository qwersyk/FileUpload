// The create / edit dialog for a share (markup in templates/_share_dialog.html).
import { $, api, fromLocalInput, showDialog, toLocalInput } from './core.js';

export function shareEditor() {

  const dialog = $('#share-dialog');
  const form = $('#share-form');
  const errorBox = $('#share-form-error');
  let editing = null;
  let onSaved = () => {};

  function field(name) { return form.elements[name]; }

  function syncExpiry() {
    const custom = field('expires_choice').value === 'custom';
    field('expires_at_local').hidden = !custom;
    field('expires_at_local').required = custom;
  }

  function fill(share, mode) {
    form.reset();
    errorBox.hidden = true;
    editing = share || null;
    $('#share-dialog-title').textContent = share ? 'Share settings' : 'New share';
    $('#share-form-submit').textContent = share ? 'Save changes' : 'Create share';
    field('custom_code').readOnly = Boolean(share);
    $('#sf-code-hint').textContent = share ? 'The code cannot be changed.' : 'Leave empty for a random code.';
    $('#draft').hidden = Boolean(share);
    $('#sf-state').hidden = !share;
    $('#sf-remove-pin-row').hidden = !(share && share.has_pin);
    $('#sf-reset-row').hidden = !(share && share.download_count);
    $('#sf-paused-row').hidden = !share;
    $('#sf-more').open = Boolean(share && (share.note || share.admin_only || share.max_files || share.max_size_mb || share.max_downloads || share.allowed_file_types !== 'any'));
    field('pin_code').placeholder = share && share.has_pin ? 'Set. Type to replace' : 'None';

    field('mode').value = mode || form.dataset.mode;
    field('expires_choice').value = Number(form.dataset.hours) ? form.dataset.hours : '';
    $('#sf-private').hidden = true;
    if (share) {
      field('expires_choice').value = '';
      $('#sf-private').hidden = share.allow_download || share.allow_upload;
      field('mode').value = share.allow_download
        ? (share.allow_upload ? 'exchange' : 'send')
        : (share.allow_upload ? 'collect' : 'private');
      field('custom_name').value = share.name || '';
      field('custom_code').value = share.code;
      field('note').value = share.note || '';
      field('admin_only').checked = share.admin_only;
      field('paused').checked = !share.is_active;
      field('max_files').value = share.max_files || '';
      field('max_size_mb').value = share.max_size_mb || '';
      field('max_downloads').value = share.max_downloads || '';
      const types = field('allowed_file_types');
      if (![...types.options].some((option) => option.value === share.allowed_file_types)) {
        types.add(new Option(share.allowed_file_types, share.allowed_file_types));
      }
      types.value = share.allowed_file_types;
      $('#sf-reset-hint').textContent = `Reset the download counter (now ${share.download_count})`;
      if (share.expires_at) {
        field('expires_choice').value = 'custom';
        field('expires_at_local').value = toLocalInput(share.expires_at);
      }
    }
    syncExpiry();
  }

  function collect() {
    const number = (name) => (field(name).value === '' ? null : Number(field(name).value));
    const data = {
      custom_name: field('custom_name').value.trim(),
      note: field('note').value.trim(),
      allow_download: ['send', 'exchange'].includes(field('mode').value),
      allow_upload: ['collect', 'exchange'].includes(field('mode').value),
      admin_only: field('admin_only').checked,
      allowed_file_types: field('allowed_file_types').value,
      max_files: number('max_files'),
      max_size_mb: number('max_size_mb'),
      max_downloads: number('max_downloads'),
    };
    if (editing) data.is_active = !field('paused').checked;
    if (!editing && field('custom_code').value.trim()) data.custom_code = field('custom_code').value.trim();
    if (field('pin_code').value) data.pin_code = field('pin_code').value;
    if (field('remove_pin').checked) data.remove_pin = true;
    if (field('reset_downloads').checked) data.reset_downloads = true;

    const choice = field('expires_choice').value;
    if (choice === 'custom') {
      data.expires_at = fromLocalInput(field('expires_at_local').value);
    } else if (choice === '') {
      data.expires_at = null;
    } else {
      data.expires_hours = Number(choice);
    }
    return data;
  }

  if (form) {
    const submit = $('#share-form-submit');
    dialog.addEventListener('cancel', event => {
      if (dialog.getAttribute('aria-busy') === 'true') event.preventDefault();
    });
    field('pin_code').addEventListener('input', () => { field('remove_pin').checked = false; });
    field('remove_pin').addEventListener('change', () => { field('pin_code').value = ''; });
    field('expires_choice').addEventListener('change', syncExpiry);
    form.addEventListener('invalid', event => {
      if (event.target.closest('#sf-more')) $('#sf-more').open = true;
    }, true);
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      if (submit.disabled) return;
      submit.disabled = true;
      dialog.setAttribute('aria-busy', 'true');
      form.inert = true;
      errorBox.hidden = true;
      try {
        const url = editing ? `/admin/session/${editing.id}/edit` : '/admin/session/create';
        const result = await api(url, { json: collect() });
        dialog.close();
        onSaved(result.session, !editing);
      } catch (error) {
        errorBox.textContent = error.message;
        errorBox.hidden = false;
        errorBox.scrollIntoView({ block: 'nearest' });
      } finally {
        form.inert = false;
        dialog.removeAttribute('aria-busy');
        submit.disabled = false;
      }
    });
  }

  /** Open the dialog. Pass a share (from /admin/session/<id>/get) to edit it. */
  return function openShareForm(share, saved, mode) {
    onSaved = saved || (() => {});
    fill(share, mode);
    showDialog(dialog);
  }
}
