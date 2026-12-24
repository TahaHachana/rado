// Sums up what a document shows: its text, links and images. Two that differ show other things.
function() {
  let hash = 0, length = 0;
  const add = (text) => {
    for (let i = 0; i < text.length; i++) hash = (Math.imul(hash, 31) + text.charCodeAt(i)) | 0;
    length += text.length;
  };
  const hidden = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE']);
  const walk = (root) => {
    const walker = document.createTreeWalker(root, 5, (node) => (hidden.has(node.nodeName) ? 2 : 1));
    for (let node = walker.currentNode; node; node = walker.nextNode()) {
      if (node.nodeType === 3) {
        add(node.data.trim());
      } else if (node.nodeType === 1) {
        for (const name of ['href', 'src']) if (node.hasAttribute(name)) add(node.getAttribute(name));
        if (node.shadowRoot) walk(node.shadowRoot);
      }
    }
  };
  if (document.body) walk(document.body);
  return [hash, length];
}
