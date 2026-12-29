// Capture the handles while the drop event is active. A directory reader
// can return multiple batches even when the first one contains fewer than 100 files.
export async function droppedFiles(data) {
  const entries = [...(data.items || [])].map(item => item.webkitGetAsEntry?.()).filter(Boolean);
  if (!entries.length) return [...data.files].map(file => ({ file, path: '' }));
  const files = [];
  async function walk(entry) {
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      const path = entry.fullPath.replace(/^\//, '');
      files.push({ file, path: path.includes('/') ? path : '' });
      return;
    }
    const reader = entry.createReader();
    for (;;) {
      const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
      if (!batch.length) break;
      await Promise.all(batch.map(walk));
    }
  }
  await Promise.all(entries.map(walk));
  return files;
}
