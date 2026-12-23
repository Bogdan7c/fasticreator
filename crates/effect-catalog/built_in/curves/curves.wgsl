// Кривые: сначала общая, затем своя у каждого канала.
struct Params {
    master: Curve,
    red: Curve,
    green: Curve,
    blue: Curve,
}

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let bent = curve_of(p.master, straight(color));
    let channels = vec3f(
        curve_at(p.red, bent.r),
        curve_at(p.green, bent.g),
        curve_at(p.blue, bent.b),
    );
    return premultiplied(channels, color.a);
}
