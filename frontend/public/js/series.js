// Client-side model of one run: frames indexed by day plus run metadata.
// Pure (no DOM) so it can be unit tested.

export const POLICIES = ['traditional', 'demand_driven'];

export class RunState {
  constructor() {
    this.reset(null);
  }

  reset(run) {
    this.run = run;
    this.frames = [];
    this.status = run?.status ?? null;
    this.summary = run?.summary ?? null;
    this.viewers = 0;
    this.nodes = ['Retailer', 'Distributor', 'Factory', 'Supplier'];
    this.error = null;
  }

  get totalDays() {
    return this.run?.total_days ?? 0;
  }

  /** Number of contiguous frames available from day 0. */
  get available() {
    let n = 0;
    while (n < this.frames.length && this.frames[n]) n++;
    return n;
  }

  get isLive() {
    return this.status === 'queued' || this.status === 'running';
  }

  addFrames(frames) {
    for (const f of frames) {
      if (f && Number.isInteger(f.day) && f.day >= 0 && f.day < 5000) this.frames[f.day] = f;
    }
  }

  frameAt(day) {
    return this.frames[day] ?? null;
  }

  /** Applies a server WebSocket message; returns its type. */
  apply(msg) {
    switch (msg.type) {
      case 'hello':
        this.reset(msg.run);
        if (Array.isArray(msg.nodes)) this.nodes = msg.nodes;
        this.viewers = msg.viewers ?? 0;
        break;
      case 'snapshot':
        this.addFrames(msg.frames ?? []);
        break;
      case 'tick':
        this.addFrames([msg.frame]);
        if (this.status === 'queued') this.status = 'running';
        break;
      case 'status':
        this.status = msg.status;
        if (msg.summary) this.summary = msg.summary;
        if (msg.error) this.error = msg.error;
        break;
      case 'viewers':
        this.viewers = msg.count ?? this.viewers;
        break;
      default:
        break;
    }
    return msg.type;
  }

  /** Values of `pick(frame)` for days [0, upto). */
  series(pick, upto = this.available) {
    const out = new Array(Math.max(0, upto));
    for (let d = 0; d < upto; d++) {
      const f = this.frames[d];
      out[d] = f ? pick(f) : null;
    }
    return out;
  }

  orders(policy, node, upto) {
    return this.series((f) => f[policy].nodes[node].order, upto);
  }

  totalInventory(policy, upto) {
    return this.series((f) => f[policy].nodes.reduce((s, n) => s + n.on_hand, 0), upto);
  }

  demand(upto) {
    return this.series((f) => f.demand, upto);
  }
}

/** Builds the run-creation payload from UI control values. */
export function buildParams(v) {
  const p = {
    days: v.days,
    seed: v.seed,
    noise_cv: v.noise,
    known_promotion: !!v.knownPromotion,
    shock: v.shockOn ? { start_day: v.shockStart, duration: v.shockDuration, multiplier: v.shockMultiplier } : null,
    disruption: v.disruptionOn
      ? { start_day: v.disruptionStart, duration: v.disruptionDuration, capacity_factor: v.disruptionCapacity }
      : null,
    lead_times: { retailer: v.ltRetailer, distributor: v.ltDistributor, factory: v.ltFactory, supplier: v.ltSupplier },
  };
  if (p.shock && p.shock.start_day >= p.days) p.shock.start_day = Math.max(0, p.days - p.shock.duration - 1);
  if (p.disruption && p.disruption.start_day >= p.days) p.disruption.start_day = Math.max(0, p.days - p.disruption.duration - 1);
  return p;
}

/** Inverse of buildParams: maps stored scenario params onto UI values. */
export function paramsToControls(params, defaults) {
  const p = { ...defaults, ...params };
  const lt = { ...defaults.lead_times, ...(params.lead_times ?? {}) };
  const shock = params.shock === undefined ? defaults.shock : params.shock;
  const dis = params.disruption === undefined ? defaults.disruption : params.disruption;
  return {
    days: p.days,
    seed: p.seed,
    noise: p.noise_cv,
    knownPromotion: !!p.known_promotion,
    shockOn: !!shock,
    shockStart: shock?.start_day ?? 60,
    shockDuration: shock?.duration ?? 14,
    shockMultiplier: shock?.multiplier ?? 1.6,
    disruptionOn: !!dis,
    disruptionStart: dis?.start_day ?? 70,
    disruptionDuration: dis?.duration ?? 28,
    disruptionCapacity: dis?.capacity_factor ?? 0.25,
    ltRetailer: lt.retailer,
    ltDistributor: lt.distributor,
    ltFactory: lt.factory,
    ltSupplier: lt.supplier,
  };
}
