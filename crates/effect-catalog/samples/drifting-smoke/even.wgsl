// Давление: там, куда натекло больше, чем вытекло, оно растёт. Прежний ответ — хорошее начало для нового.
fn advance(cell: vec2u, now: Now) {
    let own = vec2i(cell);
    let right = vec2i(1, 0);
    let down = vec2i(0, 1);
    let gathers = (flow_at(own + right).x - flow_at(own - right).x + flow_at(own + down).y - flow_at(own - down).y) * 0.5;
    let around = push_before_at(own + right) + push_before_at(own - right) + push_before_at(own + down) + push_before_at(own - down);
    push[push_place(cell)] = (around - gathers) * 0.25;
}
