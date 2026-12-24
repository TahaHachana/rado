// Resolves to whether the document of `this` hears of the mouse within some milliseconds.
function (limit) {
  const window = this.ownerDocument.defaultView;
  return new Promise((resolve) => {
    const seen = () => end(true);
    const end = (yes) => {
      window.removeEventListener('mousemove', seen, true);
      resolve(yes);
    };
    window.addEventListener('mousemove', seen, true);
    setTimeout(end, limit, false);
  });
}
