// Доля, на которую за отсчёт приближается к цели то, что за `seconds` проходит всё, кроме одной тысячной.
fn approach(seconds: f32) -> f32 { return 1.0 - fall(6.907755 / (seconds * rate)); }

// Исчезающе малое — это тишина.
fn quieted(sample: f32) -> f32 { return select(sample, 0.0, abs(sample) < 1e-20); }

fn run(channel: u32) {
    var held = pressed(0u, channel);
    for (var frame = 0u; frame < frames; frame++) {
        var loudest = 0.0;
        // Оба канала слушают ведущий звук целиком: иначе картина качалась бы из стороны в сторону.
        for (var other = 0u; other < channels; other++) { loudest = max(loudest, abs(key(frame, other))); }
        let wanted = min(loudest * (1.0 + 15.0 * sensitivity(frame)), 1.0);
        let seconds = select(release(frame), attack(frame), wanted > held);
        held = quieted(held + (wanted - held) * approach(seconds));
        put(frame, channel, input(frame, channel) * (1.0 - amount(frame) * held));
    }
    set_pressed(0u, channel, held);
}
