import { $, api } from './core.js';
import { appear } from './motion.js';

const code = $('#code');
const form = code.form;
const error = $('#code-error');
const submit = $('button[type=submit]', form);
let lookup;

const signPanel = $('#sign-panel');
if (signPanel) {
  const openPanel = $('#open-panel');
  const loginUrl = $('.mode-link', openPanel).pathname;

  function switchPanel(signingIn) {
    if (signingIn === !signPanel.hidden) return;
    reset();
    signPanel.hidden = !signingIn;
    openPanel.hidden = signingIn;
    const active = signingIn ? signPanel : openPanel;
    document.title = (signingIn ? 'Sign in' : 'Shared files') + ' · FileUpload';
    // The folder and page action stay in place while the inputs change.
    appear($('form', active));
    if (signingIn) appear($('#key-entry'));
  }

  for (const link of document.querySelectorAll('.mode-link[aria-controls]')) {
    link.addEventListener('click', event => {
      if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      history.pushState(null, '', link.href);
      switchPanel(link.pathname === loginUrl);
      if (event.detail === 0) (signPanel.hidden ? code : $('#username')).focus({ preventScroll: true });
    });
  }
  window.addEventListener('popstate', () => switchPanel(location.pathname === loginUrl));
}

function reset() {
  lookup = null;
  submit.disabled = false;
  form.removeAttribute('aria-busy');
  code.removeAttribute('aria-invalid');
  error.hidden = true;
}

code.addEventListener('input', reset);
window.addEventListener('pageshow', event => { if (event.persisted) reset(); });

form.addEventListener('submit', async event => {
  event.preventDefault();
  if (lookup) return;
  const url = new URL(form.action);
  url.searchParams.set('code', code.value.trim());
  form.setAttribute('aria-busy', 'true');
  submit.disabled = true;
  lookup = url;
  try {
    const result = await api(url);
    if (!result?.url) throw new Error('Could not open this share. Try again.');
    if (lookup === url) window.location.assign(result.url);
  } catch (reason) {
    if (lookup !== url) return;
    reset();
    if ([400, 404].includes(reason.status)) code.setAttribute('aria-invalid', 'true');
    error.textContent = reason.message;
    error.hidden = false;
    code.focus({ preventScroll: true });
  }
});
