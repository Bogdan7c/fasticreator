// Размытый следующий клип проступает сквозь размытый нынешний.
fn pixel(incoming: Screen, outgoing: Screen, at: Place) -> Screen {
    return mix(outgoing, incoming, smoothstep(0.0, 1.0, at.progress));
}
