// Connect and Settings pages: tokens, connected apps, password, cleanup.
import { $, $$, api, buildDialog, confirmDialog, copyText, h, icon, toast } from './core.js';

export function account({ refresh }) {
  // --- Tokens and connected apps ---------------------------------------------

  for (const button of $$('[data-revoke]')) {
    button.addEventListener('click', async () => {
      const yes = await confirmDialog({
        title: `Remove access for ${button.dataset.name}?`,
        message: 'It stops working immediately. You can connect it again later.',
        confirm: 'Remove access',
        danger: true,
      });
      if (!yes) return;
      try {
        await api(`/admin/tokens/${button.dataset.revoke}/revoke`, { method: 'POST' });
        refresh('Access removed');
      } catch (error) { toast(error.message, 'error'); }
    });
  }

  $('#new-token')?.addEventListener('click', () => {
    const name = h('input', { class: 'input', id: 'token-name', required: true, maxLength: 120, placeholder: 'Backup script' });
    const write = h('input', { type: 'checkbox', checked: false });
    const expires = h('select', { class: 'input', id: 'token-expires' },
      h('option', { value: '0' }, 'Never'), h('option', { value: '30' }, 'In 30 days'),
      h('option', { value: '90' }, 'In 90 days'), h('option', { value: '365' }, 'In 1 year'));
    const error = h('p', { class: 'alert alert-error', role: 'alert', hidden: true });
    const submit = h('button', { class: 'btn btn-primary', type: 'submit' }, 'Create token');
    const form = h('form', { class: 'stack' },
      h('div', { class: 'field' }, h('label', { for: 'token-name' }, 'Name'), name,
        h('span', { class: 'hint' }, 'Where you will use it, so you can recognise it later.')),
      h('div', { class: 'field' }, h('label', { for: 'token-expires' }, 'Expires'), expires),
      h('label', { class: 'check' }, write,
        h('div', {}, h('b', {}, 'Allow changes'), h('span', {}, 'Without this the token can only read.'))),
      error,
      h('div', { class: 'row' }, h('span', { class: 'spacer' }),
        h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Cancel'), submit));
    const dialog = buildDialog({ title: 'New personal token', body: form });
    let created = false;
    dialog.addEventListener('close', () => { if (created) refresh('Token created'); });
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      submit.disabled = true;
      try {
        const result = await api('/admin/tokens/create', {
          json: { name: name.value, write: write.checked, expires_days: Number(expires.value) },
        });
        created = true;
        form.replaceChildren(
          h('p', { class: 'muted' }, 'Copy the token now. It is stored only as a hash, so it cannot be shown again.'),
          h('div', { class: 'token-box' }, result.token),
          h('div', { class: 'row' },
            h('button', { class: 'btn btn-primary', type: 'button', onclick: () => copyText(result.token, 'Token copied') }, icon('copy'), 'Copy token'),
            h('span', { class: 'spacer' }),
            h('button', { class: 'btn', type: 'button', 'data-close': true }, 'Done')));
      } catch (cause) {
        error.textContent = cause.message;
        error.hidden = false;
        submit.disabled = false;
      }
    });
  });

  // --- Password --------------------------------------------------------------

  const passwordForm = $('#password-form');
  passwordForm?.addEventListener('submit', async (event) => {
    event.preventDefault();
    const error = $('#password-error');
    const fields = passwordForm.elements;
    error.hidden = true;
    if (fields.new.value !== fields.repeat.value) {
      error.textContent = 'The two new passwords do not match.';
      error.hidden = false;
      return;
    }
    try {
      await api('/admin/password', { json: { current: fields.current.value, new: fields.new.value } });
      passwordForm.reset();
      toast('Password changed');
    } catch (cause) {
      error.textContent = cause.message;
      error.hidden = false;
    }
  });

  // --- Cleanup ---------------------------------------------------------------

  $('#purge')?.addEventListener('click', async () => {
    try {
      const { removed } = await api('/admin/purge-expired', { method: 'POST' });
      if (removed) refresh();
      toast(removed ? `Removed ${removed} expired ${removed === 1 ? 'upload' : 'uploads'}` : 'Nothing has expired');
    } catch (error) { toast(error.message, 'error'); }
  });

  $('#prefs-form')?.addEventListener('submit', async event => {
    event.preventDefault();
    const fields = event.currentTarget.elements;
    try {
      await api('/admin/preferences', { json: { mode: fields.mode.value, hours: Number(fields.hours.value) } });
      toast('Sharing defaults saved');
    } catch (error) { toast(error.message, 'error'); }
  });
}
