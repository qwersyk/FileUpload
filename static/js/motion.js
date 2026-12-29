// Only paint and transform are animated. Data changes never wait for entrance effects.
const reduce = matchMedia('(prefers-reduced-motion: reduce)');
const ease = 'cubic-bezier(.2,.72,.22,1)';

export function appear(node) {
  if (!node?.animate || reduce.matches) return;
  node.animate([{ opacity: 0, transform: 'translateY(5px)' }, { opacity: 1, transform: 'none' }],
    { duration: 205, easing: ease });
}

export function dismiss(node) {
  if (!node) return;
  node.inert = true;
  if (reduce.matches || !node.animate) return node.remove();
  node.animate([{ opacity: 1 }, { opacity: 0, transform: 'scale(.98)' }],
    { duration: 110, fill: 'forwards', easing: 'ease-out' }).finished
    .catch(() => {}).then(() => node.remove());
}

// Measure the displayed rows once before a synchronous render. Only move items
// that stayed in view. This also works when the server replaces the row nodes.
function visibleRows(root) {
  const rows = new Map();
  for (const node of root.querySelectorAll('[data-motion]')) {
    if (node.hidden) continue;
    const rect = node.getBoundingClientRect();
    // Both lists and grids are laid out in document order.
    if (rect.top >= innerHeight) break;
    if (rect.height && rect.bottom > 0) rows.set(node.dataset.motion, { node, rect });
    if (rows.size >= 48) break;
  }
  return rows;
}

export function capture(root) {
  if (!root || reduce.matches || !root.isConnected) return () => {};
  const before = visibleRows(root);
  return (next = root) => {
    if (!before.size || !next.isConnected || reduce.matches) return;
    for (const [key, { node, rect }] of visibleRows(next)) {
      const prev = before.get(key)?.rect;
      if (!prev) { appear(node); continue; }
      const dx = prev.left - rect.left, dy = prev.top - rect.top;
      if (Math.abs(dx) + Math.abs(dy) < 1) continue;
      if (Math.abs(dx) > 140 || Math.abs(dy) > 190) { appear(node); continue; }
      node.animate([{ transform: 'translate(' + dx + 'px,' + dy + 'px)' }, { transform: 'none' }],
        { duration: 235, easing: ease });
    }
  };
}

// Called only after the server has confirmed a deletion.
export async function removeRows(root, keys) {
  if (!root?.isConnected) return;
  const ids = new Set(keys.map(String));
  const rows = [...root.querySelectorAll('[data-motion]')].filter(row => ids.has(row.dataset.motion));
  const finish = capture(root);
  const leaving = rows.filter(node => {
    const rect = node.getBoundingClientRect();
    return rect.bottom > 0 && rect.top < innerHeight;
  });
  rows.forEach(row => { row.inert = true; });
  if (!reduce.matches) {
    await Promise.allSettled(leaving.map(node =>
      node.animate([{ opacity: 1 }, { opacity: 0, transform: 'scale(.97)' }],
        { duration: 140, easing: 'ease-out' }).finished));
  }
  rows.forEach(row => row.remove());
  finish();
}
