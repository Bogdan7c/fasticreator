// Изгиб картинки по сетке.
struct Params {
    mesh: Grid,
}

// Сетка говорит, куда ушла каждая точка, а рисовать надо наоборот: откуда точка сюда пришла. Ответ
// уточняется за несколько шагов.
const STEPS = 4;

fn area(picture: AnyPicture, at: Place, p: Params) -> AsStored {
    var source = at.uv;
    for (var step = 0; step < STEPS; step += 1) {
        source = at.uv - grid_at(p.mesh, source);
    }
    // За краем картинки пусто; сам край сглажен на один пиксель.
    let inside = clamp((0.5 - abs(source - 0.5)) / at.texel + 0.5, vec2f(0.0), vec2f(1.0));
    return look(picture, source) * (inside.x * inside.y);
}
