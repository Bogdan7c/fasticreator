// Сто звёзд слетаются в круг волной и медленно вращаются вместе.
scene({ width: 1920, height: 1080, fps: 30, length: 6 });
rect({ size: [1920, 1080], fill: ["#101218", "#2b2140"], gradientCourse: "radial" });
const colors = ["#ff7a3d", "#ffd166", "#06d6a0", "#4cc9f0", "#f72585"];
const stars = Array.from({ length: 100 }, (_, index) => {
    const ring = Math.floor(index / 20);
    const angle = (index % 20) / 20 * 2 * Math.PI + ring * 0.16;
    const radius = 130 + ring * 80;
    const place = [Math.cos(angle) * radius, Math.sin(angle) * radius];
    const start = [(Math.random() - 0.5) * 2600, (Math.random() - 0.5) * 1600];
    const delay = ring * 0.15 + (index % 20) * 0.02;
    const size = 34 + ring * 6;
    return star({ at: place, size: [size, size], tips: 5, corners: 3, fill: colors[ring] })
        .keys("at", { [delay]: start, [delay + 1.2]: place }, "smooth_finish")
        .keys("rotation", { 0: 0, 6: 360 }, "linear")
        .keys("opacity", { [delay]: 0, [delay + 0.4]: 100 });
});
graphic(stars).during("turn", { turn: 12 });
