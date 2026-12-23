// То же, но светлое только там, куда пускает маска, а вокруг чёрное.
struct Params { level: f32 }

fn pixel(color: Screen, mask: texture_2d<f32>, at: Place, p: Params) -> Screen {
    return premultiplied(vec3f(p.level * look(mask, at.uv).r), color.a);
}
