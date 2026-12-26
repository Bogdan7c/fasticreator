fn advance(cell: vec2u, now: Now) {
    let place = cloth_place(cell);
    let knot = cloth[place];
    cloth[place].way = (knot.place - knot.from_) / now.dt;
}
