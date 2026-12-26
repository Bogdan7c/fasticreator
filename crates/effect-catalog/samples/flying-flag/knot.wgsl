struct Knot {
    // Место узла: картинка в плоскости xy, глубина — к зрителю.
    place: vec3f,
    is_ready: f32,
    way: vec3f,
    spare: f32,
    // Где узел был в начале шага.
    from_: vec3f,
    spare_too: f32,
}

// Место узла на ровной картинке.
fn flat_place(cell: vec2u, size: vec2u, aspect: f32) -> vec3f {
    let share = vec2f(cell) / vec2f(size - 1u);
    return vec3f(share * vec2f(aspect, 1.0), 0.0);
}
