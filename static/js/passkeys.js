import { $, $$, api, buildDialog, h, icon } from './core.js';

const supported = window.isSecureContext && window.PublicKeyCredential && navigator.credentials;
const base = '/api/passkeys/';
const decode = (str) => Uint8Array.from(atob(str.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
const encode = (buffer) => btoa(String.fromCharCode(...new Uint8Array(buffer)))
  .replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

// Convert only the fields we use. Also works on Safari versions without toJSON().
async function verify(action, params = {}, metadata = {}, signal) {
  const { options } = await api(base + action + '/options', { json: params });
  const register = action === 'register';
  options.challenge = decode(options.challenge);
  if (register) {
    options.user.id = decode(options.user.id);
    for (const entry of options.excludeCredentials || []) entry.id = decode(entry.id);
  }
  const opts = { publicKey: options, signal };
  const key = register ? await navigator.credentials.create(opts) : await navigator.credentials.get(opts);
  const response = { clientDataJSON: encode(key.response.clientDataJSON) };
  for (const name of ['attestationObject', 'authenticatorData', 'signature', 'userHandle']) {
    if (key.response[name]) response[name] = encode(key.response[name]);
  }
  const credential = { type: key.type, id: key.id, rawId: encode(key.rawId), response };
  return api(base + action + '/finish', { json: { credential, ...metadata } });
}

function report(error, box) {
  box.hidden = false;
  box.textContent = ({
    NotAllowedError: 'Passkey request cancelled or timed out. Try again when ready.',
    InvalidStateError: 'This device already has a passkey for this account.',
    SecurityError: 'Use the original HTTPS address for this passkey.',
    NotSupportedError: 'Choose a different device or password manager.',
  })[error.name] || error.message;
}

$('#show-password')?.addEventListener('click', event => {
  const input = $('#password');
  input.type = input.type === 'password' ? 'text' : 'password';
  const revealed = input.type === 'text';
  event.currentTarget.setAttribute('aria-label', revealed ? 'Hide password' : 'Show password');
  event.currentTarget.replaceChildren(icon(revealed ? 'eye-off' : 'eye'));
});
if (supported && $('#key-entry')) {
  $('#key-entry').hidden = false;
  $('#key-login').addEventListener('click', async event => {
    const button = event.currentTarget;
    const form = $('#login-form').elements;
    button.disabled = true;
    $('#key-error').hidden = true;
    try {
      const result = await verify('login', {}, { next: form.next?.value });
      window.location.assign(result.next);
    } catch (error) {
      report(error, $('#key-error'));
      button.disabled = false;
    }
  });
}

export function manageKeys(refresh) {

  function manage(button) {
    const id = button.dataset.removeKey;
    const label = h('input', { class: 'input', maxLength: 60, placeholder: 'My laptop', required: true, autocomplete: 'off' });
    const password = h('input', { class: 'input', type: 'password', required: true, autocomplete: 'current-password' });
    const errorBox = h('p', { class: 'alert alert-error', role: 'alert', hidden: true });
    const submit = h('button', { type: 'submit', class: 'btn ' + (id ? 'btn-danger-solid' : 'btn-primary') }, id ? 'Remove passkey' : 'Continue');
    const form = h('form', { class: 'stack' },
      id ? h('p', {}, 'You will no longer be able to sign in with “' + button.dataset.label + '”.')
         : h('label', { class: 'field' }, 'Passkey name', label),
      h('label', { class: 'field' }, 'Confirm your password', password),
      errorBox, submit);
    const dialog = buildDialog({ title: id ? 'Remove passkey?' : 'Add passkey', body: form, size: 'dialog-sm' });
    const controller = new AbortController();
    dialog.addEventListener('close', () => controller.abort());
    form.addEventListener('submit', async event => {
      event.preventDefault();
      submit.disabled = true;
      errorBox.hidden = true;
      try {
        if (id) await api(base + id + '/remove', { json: { password: password.value } });
        else await verify('register', { password: password.value, label: label.value }, {}, controller.signal);
        dialog.close();
        refresh(id ? 'Passkey removed' : 'Passkey added');
      } catch (error) {
        report(error, errorBox);
        submit.disabled = false;
      }
    });
  }
  if (supported && $('#add-key')) {
    $('#add-key').hidden = false;
    $('#key-unsupported').hidden = true;
    $('#add-key').addEventListener('click', event => manage(event.currentTarget));
  }
  for (const button of $$('[data-remove-key]')) button.addEventListener('click', () => manage(button));
}
