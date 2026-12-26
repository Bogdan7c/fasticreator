struct Params { settles: f32, size: f32 }

fn before(i: i32) -> f32 { return drift_before[u32(clamp(i, 0, i32(COLUMNS) - 1))]; }

fn advance(i: u32, now: Now, p: Params) {
    let own = before(i32(i));
    let fresh = f32(atomicExchange(&fallen[i], 0u)) / GRAINS * p.size * p.size * p.settles * 5.0 * COLUMNS / now.aspect / 60.0;
    // Крутой склон осыпается к соседям, поэтому сугроб остаётся пологим.
    let slump = (before(i32(i) - 1) + before(i32(i) + 1) - 2.0 * own) * 0.45;
    drift[i] = min(own + fresh + slump, 0.6);
}
