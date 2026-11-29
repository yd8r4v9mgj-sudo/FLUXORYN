// Animated two-lane supply chain view: material flows from the supplier
// (left) to customers (right); orders travel back upstream (dashed arcs).
// Top lane = traditional, bottom lane = demand-driven.

import { clamp, lerp } from './scales.js';
import { fmtCompact } from './format.js';

const LANES = [
  { key: 'traditional', title: 'Traditional · forecast push', color: '#f5a524' },
  { key: 'demand_driven', title: 'Demand-driven · DDMRP buffers', color: '#2dd4bf' },
];
// Screen order left -> right: Supplier, Factory, Distributor, Retailer.
const SCREEN = [3, 2, 1, 0];
const ZONE = { red: '#ef4444', yellow: '#facc15', green: '#22c55e' };

export class FlowView {
  constructor(canvas, nodeNames) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.nodeNames = nodeNames;
    this.particles = [];
    this.prev = null;
    this.curr = null;
    this.t = 1;
    this.inventoryScale = [1, 1, 1, 1];
    this.lastTs = 0;
    this.running = false;
    this.reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    new ResizeObserver(() => this.draw()).observe(canvas);
  }

  reset() {
    this.particles = [];
    this.prev = null;
    this.curr = null;
    this.inventoryScale = [1, 1, 1, 1];
  }

  /** Feeds the next frame; `interval` = ms until the following frame is expected. */
  push(frame, interval = 120) {
    if (!frame) return;
    this.prev = this.curr ?? frame;
    this.curr = frame;
    this.t = 0;
    this.interval = Math.max(30, interval);
    for (const lane of LANES) {
      frame[lane.key].nodes.forEach((n, i) => {
        const top = Math.max(n.on_hand, n.buffer?.top_of_green ?? 0);
        this.inventoryScale[i] = Math.max(this.inventoryScale[i] * 0.995, top * 1.1, 1);
      });
    }
    if (!this.reducedMotion) this.spawn(frame);
  }

  /** Jump without animation (e.g. scrubbing). */
  show(frame) {
    this.particles = [];
    this.prev = frame;
    this.curr = frame;
    this.t = 1;
    if (frame) {
      for (const lane of LANES) {
        frame[lane.key].nodes.forEach((n, i) => {
          const top = Math.max(n.on_hand, n.buffer?.top_of_green ?? 0);
          this.inventoryScale[i] = Math.max(this.inventoryScale[i], top * 1.1, 1);
        });
      }
    }
    this.draw();
  }

  layout() {
    const w = this.canvas.clientWidth;
    const h = this.canvas.clientHeight;
    const cols = 6; // source, 4 nodes, customers
    const colW = w / cols;
    const boxW = Math.min(110, colW * 0.62);
    const laneH = h / 2;
    const boxH = Math.min(118, laneH * 0.58);
    const xs = Array.from({ length: cols }, (_, i) => colW * (i + 0.5));
    return { w, h, colW, boxW, boxH, laneH, xs };
  }

  spawn(frame) {
    const L = this.layout();
    LANES.forEach((lane, li) => {
      const nodes = frame[lane.key].nodes;
      const cy = L.laneH * li + L.laneH * 0.56;
      const unit = Math.max(4, frame.demand / 6);
      // links: raw->supplier, supplier->factory, factory->distributor, distributor->retailer, retailer->customers
      const flows = [
        { from: 0, to: 1, qty: nodes[3].received },
        { from: 1, to: 2, qty: nodes[3].shipped },
        { from: 2, to: 3, qty: nodes[2].shipped },
        { from: 3, to: 4, qty: nodes[1].shipped },
        { from: 4, to: 5, qty: nodes[0].shipped },
      ];
      for (const f of flows) {
        const count = clamp(Math.round(f.qty / unit), 0, 14);
        for (let k = 0; k < count; k++) {
          this.particles.push({
            x0: L.xs[f.from] + (f.from === 0 ? 0 : L.boxW / 2),
            x1: L.xs[f.to] - (f.to === 5 ? 0 : L.boxW / 2),
            y: cy + (Math.random() - 0.5) * 16,
            p: -k / Math.max(count, 1) * 0.6,
            speed: 0.9 + Math.random() * 0.3,
            color: lane.color,
          });
        }
      }
    });
    if (this.particles.length > 900) this.particles.splice(0, this.particles.length - 900);
  }

  start() {
    if (this.running) return;
    this.running = true;
    const loop = (ts) => {
      if (!this.running) return;
      const dt = this.lastTs ? Math.min(100, ts - this.lastTs) : 16;
      this.lastTs = ts;
      this.t = Math.min(1, this.t + dt / (this.interval ?? 120));
      for (const p of this.particles) p.p += (dt / 1000) * p.speed;
      this.particles = this.particles.filter((p) => p.p < 1);
      this.draw();
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  stop() {
    this.running = false;
  }

  draw() {
    const { ctx, canvas } = this;
    const dpr = window.devicePixelRatio || 1;
    const L = this.layout();
    if (!L.w || !L.h) return;
    if (canvas.width !== Math.round(L.w * dpr) || canvas.height !== Math.round(L.h * dpr)) {
      canvas.width = Math.round(L.w * dpr);
      canvas.height = Math.round(L.h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, L.w, L.h);
    ctx.font = '12px Inter, system-ui, sans-serif';

    LANES.forEach((lane, li) => {
      const top = L.laneH * li;
      const cy = top + L.laneH * 0.56;
      ctx.fillStyle = lane.color;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'top';
      ctx.font = '600 13px Inter, system-ui, sans-serif';
      ctx.fillText(lane.title, 12, top + 10);
      if (li === 1) {
        ctx.strokeStyle = 'rgba(255,255,255,0.08)';
        ctx.beginPath();
        ctx.moveTo(0, top + 0.5);
        ctx.lineTo(L.w, top + 0.5);
        ctx.stroke();
      }

      // Conveyor line.
      ctx.strokeStyle = 'rgba(255,255,255,0.10)';
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(L.xs[0], cy);
      ctx.lineTo(L.xs[5], cy);
      ctx.stroke();

      ctx.font = '11px Inter, system-ui, sans-serif';
      ctx.fillStyle = '#8b93a7';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'top';
      ctx.fillText('Raw material', L.xs[0], cy + 14);
      ctx.fillText('Customers', L.xs[5], cy + 14);

      if (!this.curr) return;
      const a = this.prev[lane.key].nodes;
      const b = this.curr[lane.key].nodes;

      SCREEN.forEach((ni, col) => {
        const x = L.xs[col + 1];
        const node = b[ni];
        const pn = a[ni];
        this.drawNode(x, cy, L, ni, pn, node, lane);
        // Order arc going upstream (to the left neighbour).
        const order = lerp(pn.order, node.order, this.t);
        if (order > 0) this.drawOrderArc(L.xs[col], x, cy - L.boxH / 2 - 6, order, this.curr.demand, lane.color);
      });

      // Customer demand & service.
      const cust = b[0];
      ctx.textAlign = 'center';
      ctx.textBaseline = 'top';
      ctx.font = '11px Inter, system-ui, sans-serif';
      ctx.fillStyle = cust.backlog > 0.5 ? '#ef4444' : '#8b93a7';
      ctx.fillText(`demand ${fmtCompact(this.curr.demand)}/d`, L.xs[5], cy + 30);
      if (cust.backlog > 0.5) ctx.fillText(`short ${fmtCompact(cust.backlog)}`, L.xs[5], cy + 46);
    });

    for (const p of this.particles) {
      if (p.p < 0) continue;
      const x = lerp(p.x0, p.x1, p.p);
      ctx.fillStyle = p.color;
      ctx.globalAlpha = 0.85;
      ctx.fillRect(x - 2.5, p.y - 2.5, 5, 5);
    }
    ctx.globalAlpha = 1;
  }

  drawOrderArc(x0, x1, y, qty, demand, color) {
    const { ctx } = this;
    const width = clamp(qty / Math.max(1, demand), 0.3, 8);
    ctx.save();
    ctx.strokeStyle = color;
    ctx.globalAlpha = 0.55;
    ctx.setLineDash([4, 4]);
    ctx.lineWidth = width;
    ctx.beginPath();
    const mx = (x0 + x1) / 2;
    ctx.moveTo(x1, y);
    ctx.quadraticCurveTo(mx, y - 26, x0 + 12, y);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.globalAlpha = 0.9;
    ctx.fillStyle = color;
    ctx.font = '10px Inter, system-ui, sans-serif';
    ctx.textAlign = 'center';
    ctx.fillText(`order ${fmtCompact(qty)}`, mx, y - 26);
    ctx.restore();
  }

  drawNode(x, cy, L, ni, pn, node, lane) {
    const { ctx } = this;
    const bx = x - L.boxW / 2;
    const by = cy - L.boxH / 2;
    ctx.fillStyle = 'rgba(20,24,36,0.92)';
    ctx.strokeStyle = node.backlog > 0.5 ? '#ef4444' : 'rgba(255,255,255,0.14)';
    ctx.lineWidth = node.backlog > 0.5 ? 2 : 1;
    roundRect(ctx, bx, by, L.boxW, L.boxH, 10);
    ctx.fill();
    ctx.stroke();

    ctx.fillStyle = '#e8ecf4';
    ctx.font = '600 11px Inter, system-ui, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    ctx.fillText(this.nodeNames[ni] ?? `Node ${ni}`, x, by + 6);

    // Inventory gauge.
    const gx = bx + 12;
    const gw = L.boxW - 24;
    const gy = by + 24;
    const gh = L.boxH - 46;
    const scale = this.inventoryScale[ni];
    const toY = (v) => gy + gh - clamp(v / scale, 0, 1) * gh;
    ctx.fillStyle = 'rgba(255,255,255,0.05)';
    ctx.fillRect(gx, gy, gw, gh);
    if (node.buffer) {
      const z = node.buffer;
      const bands = [
        [0, z.top_of_red, ZONE.red],
        [z.top_of_red, z.top_of_yellow, ZONE.yellow],
        [z.top_of_yellow, z.top_of_green, ZONE.green],
      ];
      for (const [lo, hi, c] of bands) {
        ctx.fillStyle = c;
        ctx.globalAlpha = 0.22;
        ctx.fillRect(gx, toY(hi), gw, toY(lo) - toY(hi));
      }
      ctx.globalAlpha = 1;
      // Net flow position marker.
      const nfY = toY(Math.max(0, z.net_flow));
      ctx.strokeStyle = ZONE[z.zone] ?? '#e8ecf4';
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(gx - 4, nfY);
      ctx.lineTo(gx + gw + 4, nfY);
      ctx.stroke();
    }
    const onHand = lerp(pn.on_hand, node.on_hand, this.t);
    const barW = gw * 0.46;
    ctx.fillStyle = lane.color;
    ctx.globalAlpha = 0.9;
    ctx.fillRect(gx + (gw - barW) / 2, toY(onHand), barW, gy + gh - toY(onHand));
    ctx.globalAlpha = 1;

    ctx.font = '11px Inter, system-ui, sans-serif';
    ctx.fillStyle = '#c9cfdb';
    ctx.textBaseline = 'bottom';
    ctx.fillText(`stock ${fmtCompact(onHand)}`, x, by + L.boxH - 5);
    if (node.backlog > 0.5) {
      ctx.fillStyle = '#ef4444';
      ctx.textBaseline = 'top';
      ctx.fillText(`backlog ${fmtCompact(node.backlog)}`, x, by + L.boxH + 4);
    }
  }
}

function roundRect(ctx, x, y, w, h, r) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}
