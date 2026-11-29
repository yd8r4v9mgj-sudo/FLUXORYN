// Lightweight canvas line charts (no dependencies), HiDPI aware.

import { niceScale, linear } from './scales.js';
import { fmtCompact } from './format.js';

const css = (name, fallback) =>
  getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;

export class LineChart {
  constructor(canvas, { yFormat = fmtCompact, yMin = 0, sharedMax = null } = {}) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.yFormat = yFormat;
    this.yMin = yMin;
    this.sharedMax = sharedMax;
    this.data = { series: [], xMax: 1, bands: [], cursor: null };
    this.ro = new ResizeObserver(() => this.render());
    this.ro.observe(canvas);
  }

  set(data) {
    this.data = { ...this.data, ...data };
    this.render();
  }

  maxValue() {
    let m = 0;
    for (const s of this.data.series) for (const v of s.values) if (v !== null && v > m) m = v;
    return m;
  }

  render() {
    const { canvas, ctx } = this;
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (!w || !h) return;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const pad = { l: 44, r: 10, t: 10, b: 22 };
    const max = Math.max(this.sharedMax ? this.sharedMax() : 0, this.maxValue(), 1);
    const scale = niceScale(this.yMin, max, 5);
    const x = linear(0, Math.max(1, this.data.xMax - 1), pad.l, w - pad.r);
    const y = linear(scale.min, scale.max, h - pad.b, pad.t);
    const grid = css('--grid', 'rgba(255,255,255,0.08)');
    const muted = css('--muted', '#8b93a7');

    // Event bands (shock, disruption).
    for (const b of this.data.bands ?? []) {
      ctx.fillStyle = b.color;
      const x0 = x(b.from);
      const x1 = x(Math.min(b.to, this.data.xMax - 1));
      ctx.fillRect(x0, pad.t, Math.max(1, x1 - x0), h - pad.t - pad.b);
    }

    ctx.font = '11px Inter, system-ui, sans-serif';
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'right';
    for (const t of scale.ticks) {
      const yy = Math.round(y(t)) + 0.5;
      ctx.strokeStyle = grid;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(pad.l, yy);
      ctx.lineTo(w - pad.r, yy);
      ctx.stroke();
      ctx.fillStyle = muted;
      ctx.fillText(this.yFormat(t), pad.l - 6, yy);
    }
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    const xTicks = niceScale(0, Math.max(1, this.data.xMax - 1), 6).ticks.filter((t) => t <= this.data.xMax - 1);
    for (const t of xTicks) ctx.fillText(`d${t}`, x(t), h - pad.b + 6);

    for (const s of this.data.series) {
      ctx.strokeStyle = s.color;
      ctx.lineWidth = s.width ?? 1.75;
      ctx.setLineDash(s.dash ?? []);
      ctx.lineJoin = 'round';
      ctx.beginPath();
      let started = false;
      s.values.forEach((v, i) => {
        if (v === null || v === undefined) {
          started = false;
          return;
        }
        const px = x(i);
        const py = y(Math.min(v, scale.max));
        if (!started) {
          ctx.moveTo(px, py);
          started = true;
        } else ctx.lineTo(px, py);
      });
      ctx.stroke();
    }
    ctx.setLineDash([]);

    if (this.data.cursor !== null && this.data.cursor !== undefined) {
      const cx = Math.round(x(this.data.cursor)) + 0.5;
      ctx.strokeStyle = css('--fg', '#e8ecf4');
      ctx.globalAlpha = 0.35;
      ctx.beginPath();
      ctx.moveTo(cx, pad.t);
      ctx.lineTo(cx, h - pad.b);
      ctx.stroke();
      ctx.globalAlpha = 1;
    }
  }
}
