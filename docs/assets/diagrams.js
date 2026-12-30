// Draws the Mermaid pictures in the documentation's website (GitHub draws them by
// itself). scripts/build-docs.sh puts mermaid.min.js beside the pages; without it
// the picture's text stays, which can be read as well.
(() => {
  const pictures = [...document.querySelectorAll('pre.mermaid')];
  if (!pictures.length) return;
  const texts = pictures.map((p) => p.textContent);
  const page = document.documentElement;
  const isDark = () => ['navy', 'coal', 'ayu'].some((name) => page.classList.contains(name));
  let drawn;

  const draw = async () => {
    if (drawn === isDark()) return;
    drawn = isDark();
    window.mermaid.initialize({ startOnLoad: false, theme: drawn ? 'dark' : 'neutral' });
    pictures.forEach((p, i) => {
      p.textContent = texts[i];
      p.removeAttribute('data-processed');
    });
    await window.mermaid.run({ nodes: pictures });
  };

  const script = document.createElement('script');
  script.src = `${path_to_root}mermaid.min.js`;
  script.onload = () => {
    draw();
    new MutationObserver(draw).observe(page, { attributes: true, attributeFilter: ['class'] });
  };
  document.head.append(script);
})();
