// Общее для всех шагов чистки. Числа файла уложены с запасом по краям, как в лёгкой копии. Яркость и цвет чистятся
// порознь: шум цвета сильнее и крупнее, а мелочей в цвете глаз почти не видит.
fn unpacked(packed: vec3f) -> vec3f { return (packed - SHIFT) / GAIN; }

fn to_ycc(rgb: vec3f) -> vec3f {
    return vec3f(
        dot(rgb, vec3f(0.2126, 0.7152, 0.0722)),
        dot(rgb, vec3f(-0.114572, -0.385428, 0.5)),
        dot(rgb, vec3f(0.5, -0.454153, -0.045847)));
}

fn to_rgb(ycc: vec3f) -> vec3f {
    return vec3f(
        ycc.x + 1.5748 * ycc.z,
        ycc.x - 0.187324 * ycc.y - 0.468124 * ycc.z,
        ycc.x + 1.8556 * ycc.y);
}
