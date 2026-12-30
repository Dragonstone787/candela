// The map of the parts: wires between them, what a part is made of, and the way of a signal step by step.
(() => {
  const map = document.querySelector('.map'), svg = map.querySelector('svg'), nodes = Object.fromEntries([...map.querySelectorAll('[data-node]')].map((b) => [b.dataset.node, b])), wires = JSON.parse(map.dataset.wires), way = document.querySelector('.way'), steps = [...way.querySelectorAll('li button')]; let step = 0;
  const box = (b) => ({ l: b.offsetLeft, t: b.offsetTop, r: b.offsetLeft + b.offsetWidth, b: b.offsetTop + b.offsetHeight });
  // Parts that are joined stand beside each other, so a wire is a straight line: across where two boxes share a height, or up.
  function draw() {
    svg.setAttribute('viewBox', `0 0 ${map.clientWidth} ${map.clientHeight}`);
    svg.innerHTML = wires.map(([a, b]) => { const p = box(nodes[a]), q = box(nodes[b]), y = (Math.max(p.t, q.t) + Math.min(p.b, q.b)) / 2; return `<path data-wire="${a}-${b}" d="${p.r < q.l ? `M${p.r} ${y}H${q.l}` : `M${(p.l + p.r) / 2} ${p.t}V${q.b}`}"/>`; }).join(''); light();
  }
  function light() { const s = steps[step], n = s.dataset.nodes.split(' '), w = s.dataset.wires.split(' '); for (const [id, b] of Object.entries(nodes)) b.classList.toggle('on', n.includes(id)); for (const p of svg.children) p.classList.toggle('on', w.includes(p.dataset.wire)); }
  function part(id) { for (const [k, b] of Object.entries(nodes)) b.setAttribute('aria-pressed', k === id); for (const p of document.querySelectorAll('[data-part]')) p.toggleAttribute('data-off', p.dataset.part !== id); }
  function go(i) { step = (i + steps.length) % steps.length; steps.forEach((s, k) => (k === step ? s.setAttribute('aria-current', 'step') : s.removeAttribute('aria-current'))); const li = steps[step].parentElement, ol = li.parentElement; ol.scrollTo({ left: li.offsetLeft - ol.offsetLeft - 40, behavior: 'smooth' }); part(steps[step].dataset.nodes.split(' ').at(-1)); light(); }
  steps.forEach((s, i) => s.addEventListener('click', () => go(i))); for (const b of way.querySelectorAll('[data-step]')) b.addEventListener('click', () => go(step + +b.dataset.step));
  for (const [id, b] of Object.entries(nodes)) b.addEventListener('click', () => part(id));
  new ResizeObserver(draw).observe(map); document.fonts?.ready.then(draw); part('games'); draw();
})();
