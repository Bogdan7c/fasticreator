// Анимированный текст: три строки сменяют друг друга.
scene({ width: 1920, height: 1080, fps: 30, length: 3 });
const lines = ["Every edit", "starts with", "one good idea"];
rect({ at: [0, 0], size: [1920, 1080], fill: ["#15161a", "#2a2d36"], gradientAngle: 60, length: 7 });
lines.forEach((words, index) => {
    text(words, { start: index * 2, length: index === 2 ? 3 : 2.2, size: 150, weight: 800, color: index === 2 ? "#ff7a3d" : "#ffffff" })
        .enter("rise", { by: "letter", length: 0.7, order: "random", bounce: 30 })
        .leave("blur", { length: 0.3 });
});
const under = line([-420, 130], [420, 130], { start: 4.5, length: 2.5, line: "#ff7a3d", outlineWidth: 10, round: true });
under.enter("draw", { length: 0.6 });
