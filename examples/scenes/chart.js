// Инфографика: столбики растут от оси, над каждым — число, плавная линия показывает ход.
scene({ width: 1920, height: 1080, fps: 30, length: 6 });
const data = [["Mon", 34], ["Tue", 52], ["Wed", 47], ["Thu", 78], ["Fri", 91]];
const [floor, tallest, step, width] = [330, 560, 300, 170];
const most = Math.max(...data.map(([, value]) => value));
const x = (index) => (index - (data.length - 1) / 2) * step;
const height = (value) => (value / most) * tallest;

rect({ size: [1920, 1080], fill: "#15161a" });
text("Downloads this week", { at: [0, -440], size: 64, weight: 700 }).enter("fade", { length: 0.4 });
line([-800, floor], [800, floor], { line: "#5b606b", outlineWidth: 4 }).enter("draw", { length: 0.5 });

data.forEach(([day, value], index) => {
    const start = 0.3 + index * 0.15;
    const isBest = value === most;
    const tall = height(value);
    rect({
        start, length: 6 - start, at: [x(index), floor], pivot: [0, tall / 2], size: [width, tall],
        fill: isBest ? "#ff7a3d" : "#4a505c", cornerRadii: [18, 18, 0, 0], eachCorner: true,
    }).keys("height", { 0: 0, 0.7: tall }, [0.2, 0, 0, 1]);
    text(value, { start: start + 0.5, length: 5.5 - start, at: [x(index), floor - tall - 50], size: 54, weight: 700, color: isBest ? "#ff7a3d" : "#ffffff" })
        .enter("pop", { length: 0.4 });
    text(day, { start, length: 6 - start, at: [x(index), floor + 55], size: 40, color: "#9aa0ac" }).enter("fade", { length: 0.3 });
});
pen(data.map(([, value], index) => [x(index), floor - height(value) - 130]), {
    smooth: true, start: 1.6, length: 4.4, line: "#ffffff", outlineWidth: 6, round: true, dashes: [18, 14],
}).enter("draw", { length: 1.2 });
