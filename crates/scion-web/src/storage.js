// What an app in this page keeps (`host_storage`): each of its files is an item of `items`, which is
// localStorage. An app reads and writes while it builds a screen, and nothing else here answers at once.
// A byte is a character, so a copy of a damaged file is the same bytes.
function hostStorage(items, app, page) {
  const prefix = `scion/${app}/`;
  // Another tab has saved. This one still shows what was there before, and its next save would undo that.
  let elsewhere = false;
  page.addEventListener("storage", (e) => {
    if (e.key === null || e.key.startsWith(prefix)) elsewhere = true;
  });

  const bytesOf = (text) => Uint8Array.from(text, (c) => c.charCodeAt(0));
  const textOf = (bytes) => {
    let text = "";
    for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return text;
  };
  const answer = (bytes, buffer) => {
    if (bytes.length <= buffer.length) buffer.set(bytes);
    return bytes.length;
  };

  // The numbers are `scion_platform::storage::disk`'s: a length, or why not.
  return (op, name, buffer) => {
    const key = prefix + name;
    try {
      if (op === 1) {
        const item = items.getItem(key);
        if (item === null) return -1;
        // Not written here, and it would not survive the way through bytes.
        if (/[^\0-\xff]/.test(item)) return -2;
        return answer(bytesOf(item), buffer);
      }
      if (op === 4) {
        const names = [];
        for (let i = 0; i < items.length; i++) {
          const at = items.key(i);
          if (at.startsWith(`${key}/`) && !at.includes("/", key.length + 1)) names.push(at.slice(key.length + 1));
        }
        return answer(new TextEncoder().encode(names.join("\n")), buffer);
      }
      if (op !== 2 && op !== 3) return -2;
      if (elsewhere) return -5;
      if (op === 2) items.setItem(key, textOf(buffer));
      else items.removeItem(key);
      return 0;
    } catch (e) {
      // Without `items` the browser keeps nothing for this page.
      return e?.name === "QuotaExceededError" ? -3 : -4;
    }
  };
}
