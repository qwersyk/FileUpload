import { $, h, icon, formatBytes, showDialog, afterClose } from './core.js';

const MAX_TEXT_PREVIEW = 1024 * 1024;

// Keep keyboard navigation in the current filtered order, even after sorting.
export function createViewer(viewable, copyNote, metaLine) {
  const viewer = $('#viewer');
  const stage = $('#viewer-stage');
  const resetSwipe = imageSwipes(viewer, stage, adjacent, openViewer);
  let viewing = null;
  let request = 0;

  async function openViewer(item, placeholder) {
    resetSwipe();
    viewing = item;
    const version = ++request;
    $('#viewer-title').textContent = item.name;
    $('#viewer-sub').textContent = metaLine(item);
    const actions = [];
    if (item.text != null && (item.kind === 'note' || item.kind === 'link')) actions.push(h('button', { class: 'icon-btn', type: 'button', 'aria-label': 'Copy text', title: 'Copy text', onclick: () => copyNote(item) }, icon('copy')));
    if (item.open_url) actions.push(h('a', { class: 'icon-btn', href: item.open_url, target: '_blank', rel: 'noopener noreferrer', 'aria-label': 'Open in new tab', title: 'Open in new tab' }, icon('external')));
    else if (item.kind === 'pdf' && item.inline_url) actions.push(h('a', { class: 'icon-btn', href: item.inline_url, target: '_blank', rel: 'noopener noreferrer', 'aria-label': 'Open in new tab', title: 'Open in new tab' }, icon('external')));
    actions.push(h('a', { class: 'icon-btn', href: item.download_url, download: '', 'aria-label': 'Download', title: 'Download' }, icon('download')));
    $('#viewer-actions').replaceChildren(...actions);

    const list = viewable();
    if (list.length > 1) $('#viewer-sub').textContent += '  ·  ' + (list.indexOf(item) + 1) + ' / ' + list.length;
    const loading = placeholder || h('span', { class: 'loader', role: 'status' }, 'Loading…');
    if (viewer.open) {
      // Replacing a focused arrow also loses keyboard navigation.
      stage.firstChild.replaceWith(loading);
      if (!viewer.contains(document.activeElement)) viewer.focus({ preventScroll: true });
    } else {
      stage.replaceChildren(loading);
      if (list.length > 1) stage.append(
        h('button', { class: 'icon-btn viewer-nav prev', type: 'button', 'aria-label': 'Previous', onclick: () => step(-1) }, icon('chevron-left')),
        h('button', { class: 'icon-btn viewer-nav next', type: 'button', 'aria-label': 'Next', onclick: () => step(1) }, icon('chevron-right')));
      showDialog(viewer);
      syncZoom();
      window.visualViewport?.addEventListener('resize', syncZoom);
    }
    let node = await content(item);
    if (node instanceof HTMLImageElement) {
      try { await node.decode(); }
      catch { node = fallback(item, 'The preview could not be loaded.'); }
      if (placeholder) node.classList.add('from-thumb');
    }
    if (version === request && viewer.open) loading.replaceWith(node);
  }

  function syncZoom() {
    // Safari can resize its toolbars without changing the zoom level.
    const zoomed = window.visualViewport?.scale > 1.01;
    if (zoomed !== stage.classList.contains('zoomed')) resetSwipe();
    stage.classList.toggle('zoomed', zoomed);
  }

  function fallback(item, message = 'This file cannot be previewed here.') {
    return h('div', { class: 'viewer-fallback', dataset: { kind: item.kind } }, icon(item.kind || 'file'),
      h('p', {}, message),
      h('a', { class: 'btn btn-primary', href: item.download_url, download: '' }, icon('download'), `Download, ${formatBytes(item.size)}`));
  }

  async function content(item) {
    // A download-limited share returns metadata only. Opening it must not spend a download.
    if (!item.inline_url && !item.open_url && item.text == null) return fallback(item);
    switch (item.kind) {
      case 'link':
        return h('div', { class: 'viewer-fallback link-preview' }, icon('link'), h('p', {}, item.text),
          item.href && h('a', { class: 'btn btn-primary', href: item.href, rel: 'noopener noreferrer', target: '_blank' }, 'Open link', icon('external')));
      case 'image': return h('img', { src: item.inline_url, alt: item.name });
      case 'video': return h('video', { src: item.inline_url, controls: true, autoplay: true, playsInline: true });
      case 'audio': return h('audio', { src: item.inline_url, controls: true, autoplay: true });
      case 'pdf': return h('iframe', { src: item.inline_url, title: item.name });
      case 'html': {
        // Never allow-same-origin: the page stays in its own throwaway origin.
        const frame = h('iframe', { title: item.name, referrerPolicy: 'no-referrer' });
        frame.setAttribute('sandbox', 'allow-scripts allow-forms allow-popups allow-modals');
        frame.src = item.open_url;
        return frame;
      }
      case 'note': case 'text': case 'code': {
        if (item.size > MAX_TEXT_PREVIEW) return fallback(item, 'This file is too large to preview.');
        try {
          const response = await fetch(item.inline_url, { credentials: 'same-origin' });
          if (!response.ok || response.redirected) throw new Error('failed');
          return h('pre', { tabIndex: 0 }, await response.text());
        } catch (cause) { return fallback(item, 'The preview could not be loaded.'); }
      }
      default: return fallback(item);
    }
  }

  function adjacent(direction) {
    const list = viewable();
    const index = list.findIndex((item) => item.id === viewing?.id);
    if (index === -1 || list.length < 2) return;
    return list[(index + direction + list.length) % list.length];
  }

  function step(direction) {
    const item = adjacent(direction);
    if (item) openViewer(item);
  }

  viewer.addEventListener('close', () => {
    window.visualViewport?.removeEventListener('resize', syncZoom);
    resetSwipe();
    request++;
    viewing = null;
    $('video, audio', stage)?.pause();
    afterClose(viewer, () => stage.replaceChildren());
  });
  viewer.addEventListener('keydown', (event) => {
    if (event.target.closest('pre, video, audio, iframe')) return;
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    step(event.key === 'ArrowLeft' ? -1 : 1);
  });
  return openViewer;
}

// Drag only an image. Keep the screen edges, pinch zoom and native media controls free.
function imageSwipes(viewer, stage, adjacent, open) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let drag;

  function reset() {
    if (!drag) return;
    for (const animation of drag.animations) animation.cancel();
    drag.image.style.transform = viewer.style.transform = '';
    drag.preview?.remove();
    drag = null;
  }

  viewer.addEventListener('pointerdown', e => {
    if (e.pointerType !== 'touch') return;
    if (!e.isPrimary) return reset();
    const image = stage.firstElementChild;
    if (drag || !image?.matches('img:not(.viewer-thumb)') || stage.classList.contains('zoomed') ||
        (e.target !== stage && e.target !== image) || e.clientX < 24 || e.clientX > innerWidth - 24) return;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, time: e.timeStamp, image,
      width: stage.clientWidth, height: viewer.clientHeight, animations: [] };
  });

  stage.addEventListener('pointermove', e => {
    const d = drag;
    if (!d || e.pointerId !== d.id) return;
    const x = e.clientX - d.x, y = e.clientY - d.y;
    if (!d.axis) {
      if (Math.max(Math.abs(x), Math.abs(y)) < 4) return;
      d.axis = Math.abs(x) > Math.abs(y) ? 'x' : 'y';
      if (d.axis === 'y' && y < 0) return reset();
    }
    if (d.axis === 'y') {
      viewer.style.transform = `translateY(${Math.max(0, y)}px)`;
      return;
    }
    const direction = x < 0 ? 1 : -1;
    if (direction !== d.direction) {
      d.direction = direction;
      d.next = adjacent(direction);
      if (!d.next) return reset();
      d.preview?.remove();
      // Do not fetch a full-size file or start media playback for a tentative swipe.
      d.preview = d.next.thumb_url && d.next.thumb_url !== d.next.inline_url
        ? h('img', { class: 'viewer-thumb', src: d.next.thumb_url, alt: '' }) : null;
      if (d.preview) stage.append(d.preview);
    }
    d.image.style.transform = `translateX(${x}px)`;
    if (d.preview) d.preview.style.transform = `translateX(${x + direction * d.width}px)`;
  });

  stage.addEventListener('pointercancel', reset);
  stage.addEventListener('lostpointercapture', e => {
    if (drag?.id === e.pointerId) reset();
  });
  stage.addEventListener('pointerup', async e => {
    const d = drag;
    if (!d || e.pointerId !== d.id) return;
    if (!d.axis) return reset();
    d.id = null;
    const down = d.axis === 'y';
    // The last movement can arrive with pointerup, including a reversal.
    const distance = down ? e.clientY - d.y : (d.x - e.clientX) * d.direction;
    const limit = down ? Math.min(140, d.height * .18) : Math.min(110, d.width * .24);
    const commit = distance >= limit || (distance > 32 && distance > (e.timeStamp - d.time) * .55);
    const end = commit ? (down ? d.height : -d.direction * d.width) : 0;
    function settle(node, to) {
      const from = node.style.transform;
      node.style.transform = to;
      if (!reduced.matches) d.animations.push(node.animate([{ transform: from }, { transform: to }],
        { duration: 175, easing: 'cubic-bezier(.2,.72,.22,1)' }));
    }
    if (down) settle(viewer, `translateY(${end}px)`);
    else {
      settle(d.image, `translateX(${end}px)`);
      if (d.preview) settle(d.preview, `translateX(${end + d.direction * d.width}px)`);
    }
    await Promise.allSettled(d.animations.map(a => a.finished));
    if (drag !== d) return;
    if (commit && down) {
      // The gesture already moved the dialog offscreen. Skip the usual fade-out.
      viewer.style.transition = 'none';
      viewer.close();
      requestAnimationFrame(() => { viewer.style.transition = ''; });
    }
    else if (commit) open(d.next, d.preview);
    else reset();
  });
  return reset;
}
