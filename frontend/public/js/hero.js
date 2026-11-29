// Hero visual: signals flow through an intelligence layer into a decision,
// which orchestrates the network. Static frame when reduced motion is preferred.
(() => {
  const canvas = document.querySelector('[data-hero-network]');
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  const C = { ink: '#2D3436', blue: '#5B7C68', cyan: '#9BB59C', teal: '#D9A273', line: 'rgba(45, 52, 54,0.10)', label: '#6B7280' };

  const signals = ['Demand', 'Inventory', 'Capacity', 'Orders', 'Events'].map((label, i) => ({
    x: 0.1, y: 0.18 + i * 0.16, r: 5, color: [C.cyan, C.blue, C.teal, C.blue, C.cyan][i], label,
  }));
  const intel = [0.3, 0.5, 0.7].map((y) => ({ x: 0.44, y, r: 6, color: C.ink }));
  const decision = { x: 0.7, y: 0.5, r: 13, color: C.teal };
  const outputs = [0.3, 0.5, 0.7].map((y) => ({ x: 0.92, y, r: 6, color: C.blue }));

  const edges = [];
  for (const s of signals) for (const n of intel) edges.push([s, n, 0.07]);
  for (const n of intel) edges.push([n, decision, 0.16]);
  for (const o of outputs) edges.push([decision, o, 0.16]);

  const pulses = [];
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  let w = 0;
  let h = 0;
  let last = 0;
  let spawnAcc = 0;
  let angle = 0;

  function resize() {
    const dpr = window.devicePixelRatio || 1;
    w = canvas.clientWidth;
    h = canvas.clientHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  const P = (n) => [n.x * w, n.y * h];
  function curve(a, b, t) {
    const [x0, y0] = P(a);
    const [x1, y1] = P(b);
    const cx = (x0 + x1) / 2;
    const cy = (y0 + y1) / 2 + (y1 - y0) * -0.15;
    const u = 1 - t;
    return [u * u * x0 + 2 * u * t * cx + t * t * x1, u * u * y0 + 2 * u * t * cy + t * t * y1];
  }
  function strokeCurve(a, b) {
    const [x0, y0] = P(a);
    const [x1, y1] = P(b);
    ctx.beginPath();
    ctx.moveTo(x0, y0);
    ctx.quadraticCurveTo((x0 + x1) / 2, (y0 + y1) / 2 + (y1 - y0) * -0.15, x1, y1);
    ctx.stroke();
  }

  function spawn() {
    const s = signals[Math.floor(Math.random() * signals.length)];
    const n = intel[Math.floor(Math.random() * intel.length)];
    const o = outputs[Math.floor(Math.random() * outputs.length)];
    pulses.push({ path: [[s, n], [n, decision], [decision, o]], leg: 0, t: 0, color: s.color, speed: 0.55 + Math.random() * 0.25 });
  }

  function draw(dt) {
    ctx.clearRect(0, 0, w, h);
    ctx.lineWidth = 1.2;
    for (const [a, b, alpha] of edges) {
      ctx.strokeStyle = `rgba(45, 52, 54,${alpha})`;
      strokeCurve(a, b);
    }

    // Pulses.
    for (const p of pulses) {
      p.t += (dt / 1000) * p.speed * (p.leg === 0 ? 1 : 1.4);
      if (p.t >= 1) {
        p.t = 0;
        p.leg += 1;
        if (p.leg === 2) p.color = C.teal;
      }
      if (p.leg > 2) continue;
      const [a, b] = p.path[p.leg];
      const [x, y] = curve(a, b, p.t);
      ctx.fillStyle = p.color;
      ctx.globalAlpha = 0.9;
      ctx.beginPath();
      ctx.arc(x, y, 2.6, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 1;
    }
    for (let i = pulses.length - 1; i >= 0; i--) if (pulses[i].leg > 2) pulses.splice(i, 1);

    // Nodes.
    const node = (n) => {
      const [x, y] = P(n);
      ctx.fillStyle = '#FCFBF7';
      ctx.beginPath();
      ctx.arc(x, y, n.r + 4, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = n.color;
      ctx.beginPath();
      ctx.arc(x, y, n.r, 0, Math.PI * 2);
      ctx.fill();
    };
    signals.forEach(node);
    intel.forEach(node);
    outputs.forEach(node);

    // Decision node with orchestration ring.
    const [dx, dy] = P(decision);
    const ring = Math.min(w, h) * 0.085;
    ctx.strokeStyle = 'rgba(91, 124, 104,0.16)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.arc(dx, dy, ring, 0, Math.PI * 2);
    ctx.stroke();
    ctx.strokeStyle = C.blue;
    ctx.lineWidth = 2.4;
    ctx.lineCap = 'round';
    ctx.beginPath();
    ctx.arc(dx, dy, ring, angle, angle + Math.PI * 0.6);
    ctx.stroke();
    node(decision);
    ctx.fillStyle = '#FCFBF7';
    ctx.beginPath();
    ctx.arc(dx, dy, 4.5, 0, Math.PI * 2);
    ctx.fill();

    // Labels.
    ctx.font = '500 12px Inter, system-ui, sans-serif';
    ctx.fillStyle = C.label;
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'left';
    for (const s of signals) {
      const [x, y] = P(s);
      ctx.fillText(s.label, x + 12, y - 12);
    }
    ctx.textAlign = 'center';
    ctx.fillStyle = C.ink;
    ctx.font = '600 12px Inter, system-ui, sans-serif';
    ctx.fillText('Decision', dx, dy + ring + 18);
    ctx.fillStyle = C.label;
    ctx.font = '500 11px Inter, system-ui, sans-serif';
    const [ix] = P(intel[0]);
    ctx.fillText('Intelligence', ix, h * 0.86);
    const [ox] = P(outputs[0]);
    ctx.fillText('Orchestration', Math.min(ox, w - 44), h * 0.86);
    ctx.fillText('Signals', P(signals[0])[0] + 8, h * 0.95);
  }

  function frame(ts) {
    const dt = last ? Math.min(64, ts - last) : 16;
    last = ts;
    spawnAcc += dt;
    while (spawnAcc > 260) {
      spawn();
      spawnAcc -= 260;
    }
    angle += dt * 0.0009;
    draw(dt);
    if (!document.hidden) requestAnimationFrame(frame);
    else last = 0;
  }

  resize();
  new ResizeObserver(() => {
    resize();
    if (reduce) draw(0);
  }).observe(canvas);
  if (reduce) {
    draw(0);
    return;
  }
  for (let i = 0; i < 6; i++) spawn();
  requestAnimationFrame(frame);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) requestAnimationFrame(frame);
  });
})();
