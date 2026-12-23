// Вырезает фон заданного цвета. Цвет фона выбирают на экране, поэтому и сравнение — в его сигнале.
struct Params {
    key: vec3f,
    // Насколько похожий цвет считается фоном и насколько мягок край.
    similarity: f32,
    softness: f32,
}

fn pixel(pixel_color: Screen, at: Place, p: Params) -> Screen {
    let color = straight(pixel_color);
    let key = p.key;
    let to_chroma = mat2x3f(vec3f(-0.1146, -0.3854, 0.5), vec3f(0.5, -0.4542, -0.0458));
    let gap = distance(color * to_chroma, key * to_chroma);
    let coverage = smoothstep(p.similarity, p.similarity + max(p.softness, 1e-3), gap);
    // Убираем отсвет фона: ключевой канал не ярче среднего двух других.
    var clean = color;
    if key.g >= key.b { clean.g = min(color.g, max((color.r + color.b) * 0.5, color.r)); }
    else { clean.b = min(color.b, max((color.r + color.g) * 0.5, color.g)); }
    return premultiplied(clean, pixel_color.a * coverage);
}
