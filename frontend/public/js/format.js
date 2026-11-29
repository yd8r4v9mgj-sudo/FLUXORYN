// Pure formatting helpers (no DOM) — unit tested in tests/format.test.mjs.

export function fmtInt(n) {
  if (n === null || n === undefined || Number.isNaN(n)) return '–';
  return Math.round(n).toLocaleString('en-US');
}

export function fmtCompact(n) {
  if (n === null || n === undefined || Number.isNaN(n)) return '–';
  const abs = Math.abs(n);
  if (abs >= 1e6) return `${(n / 1e6).toFixed(abs >= 1e7 ? 0 : 1)}M`;
  if (abs >= 1e3) return `${(n / 1e3).toFixed(abs >= 1e4 ? 0 : 1)}k`;
  return `${Math.round(n)}`;
}

export function fmtPct(fraction, digits = 1) {
  if (fraction === null || fraction === undefined || Number.isNaN(fraction)) return '–';
  return `${(fraction * 100).toFixed(digits)}%`;
}

export function fmtRatio(r) {
  if (r === null || r === undefined || Number.isNaN(r)) return '–';
  return `${r.toFixed(r >= 10 ? 0 : 1)}×`;
}

/**
 * Relative change of the demand-driven value vs. traditional.
 * `lowerIsBetter` decides whether a negative change is good.
 * Returns { text, good } where good is true/false/null (neutral).
 */
export function compare(traditional, demandDriven, { lowerIsBetter = true, asPoints = false } = {}) {
  if (traditional === null || demandDriven === null || traditional === undefined || demandDriven === undefined) {
    return { text: '–', good: null };
  }
  if (asPoints) {
    const pts = (demandDriven - traditional) * 100;
    if (Math.abs(pts) < 0.05) return { text: '±0.0 pts', good: null };
    const good = lowerIsBetter ? pts < 0 : pts > 0;
    return { text: `${pts > 0 ? '+' : '−'}${Math.abs(pts).toFixed(1)} pts`, good };
  }
  if (Math.abs(traditional) < 1e-9) return { text: '–', good: null };
  const change = ((demandDriven - traditional) / Math.abs(traditional)) * 100;
  if (Math.abs(change) < 0.05) return { text: '±0%', good: null };
  const good = lowerIsBetter ? change < 0 : change > 0;
  return { text: `${change > 0 ? '+' : '−'}${Math.abs(change).toFixed(1)}%`, good };
}

export function escapeHtml(s) {
  return String(s ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

export function timeAgo(iso, now = Date.now()) {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return '';
  const s = Math.max(0, Math.round((now - t) / 1000));
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m}m ago`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h}h ago`;
  return `${Math.round(h / 24)}d ago`;
}
