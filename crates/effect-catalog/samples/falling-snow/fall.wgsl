struct Params { speed: f32, flutter: f32, seed: f32 }

// Снежинка за краем возвращается с другой стороны: ветер не оставляет пустых мест.
fn wrapped(x: f32, wide: f32) -> f32 { return x - floor(x / wide) * wide; }

fn advance(i: u32, now: Now, p: Params) {
    var flake = flakes[i];
    let own = scrambled(i ^ scrambled(u32(p.seed)));
    // Поле шире картинки: у края снег не обрывается.
    let wide = now.aspect * 1.2;
    if flake.falls == 0u {
        flake.near = random(own, 0u);
        flake.place = vec2f(random(own, 1u) * wide, random(own, 2u) * 1.1 - 0.1);
        flake.falls = 1u;
    }
    let slow = mix(0.12, 0.34, flake.near) * p.speed;
    let sway = swirl(flake.place * 2.5, now.seconds * 0.25) * 0.06 * p.flutter;
    let wanted = vec2f(0.0, slow * now.gravity.y / 0.926) + now.wind * mix(0.35, 0.8, flake.near) + sway;
    flake.way += (wanted - flake.way) * min(now.dt * 3.0, 1.0);
    flake.place += flake.way * now.dt;
    let along = (wrapped(flake.place.x, wide) / wide * 1.2 - 0.1) * COLUMNS;
    let column = u32(clamp(along, 0.0, COLUMNS - 1.0));
    if flake.place.y > 1.02 - drift[column] * flake.near {
        // Упавшее мимо картинки сугроба не прибавляет: иначе у краёв выросли бы горы.
        if along >= 0.0 && along < COLUMNS { atomicAdd(&fallen[column], u32(flake.near * GRAINS)); }
        flake.falls += 1u;
        flake.place = vec2f(random(own, flake.falls * 3u) * wide, -0.05 - 0.1 * random(own, flake.falls * 3u + 1u));
    }
    flake.place.x = wrapped(flake.place.x, wide);
    flakes[i] = flake;
}
