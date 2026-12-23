// Один клип растворяется в другом.
fn pixel(outgoing: Screen, incoming: Screen, at: Place) -> Screen {
    return mix(outgoing, incoming, at.progress);
}
