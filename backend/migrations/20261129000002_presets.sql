-- Curated public scenarios. Fixed ids so they are stable across environments.
INSERT INTO scenarios (id, owner_id, name, description, params, is_preset, is_public, sort_order) VALUES
(
    '00000000-0000-4000-8000-000000000001', NULL,
    'Unexpected demand spike',
    'A 14-day surge of +60% hits the retailer without warning. Watch forecast-driven ordering amplify it upstream while DDMRP buffers absorb it.',
    '{"days": 180, "seed": 42, "shock": {"start_day": 60, "duration": 14, "multiplier": 1.6}}',
    TRUE, TRUE, 10
),
(
    '00000000-0000-4000-8000-000000000002', NULL,
    'Steady business',
    'Seasonal but calm demand. The control case: with little volatility both policies perform similarly (DDMRP may even hold a bit more stock). Differences appear once variability arrives.',
    '{"days": 180, "seed": 7, "shock": null}',
    TRUE, TRUE, 20
),
(
    '00000000-0000-4000-8000-000000000003', NULL,
    'Planned promotion',
    'A known promotion doubles demand for two weeks. Both policies may plan for it: forecast uplift versus DDMRP demand adjustment factors.',
    '{"days": 180, "seed": 11, "known_promotion": true, "shock": {"start_day": 70, "duration": 14, "multiplier": 2.0}}',
    TRUE, TRUE, 30
),
(
    '00000000-0000-4000-8000-000000000004', NULL,
    'Factory disruption',
    'Factory capacity drops to 25% for four weeks. Compare how quickly each chain recovers service.',
    '{"days": 240, "seed": 3, "shock": null, "disruption": {"start_day": 70, "duration": 28, "capacity_factor": 0.25}}',
    TRUE, TRUE, 40
),
(
    '00000000-0000-4000-8000-000000000005', NULL,
    'Volatile market',
    'High day-to-day noise (CV 45%) and long supplier lead times: the conditions where demand-driven planning pays off most.',
    '{"days": 365, "seed": 21, "noise_cv": 0.45, "shock": null, "lead_times": {"retailer": 2, "distributor": 5, "factory": 8, "supplier": 14}}',
    TRUE, TRUE, 50
);
