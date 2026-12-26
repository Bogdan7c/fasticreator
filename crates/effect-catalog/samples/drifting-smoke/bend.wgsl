// Течение отворачивает от высокого давления: после этого оно нигде не копится.
fn advance(cell: vec2u, now: Now) {
    let own = vec2i(cell);
    let right = vec2i(1, 0);
    let down = vec2i(0, 1);
    let slope = vec2f(push_at(own + right) - push_at(own - right), push_at(own + down) - push_at(own - down)) * 0.5;
    flow[flow_place(cell)] -= slope;
}
