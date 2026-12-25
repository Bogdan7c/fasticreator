// Логотип рисует себя сам, затем выезжает название.
scene({ width: 1920, height: 1080, fps: 30, length: 5 });
rect({ size: [1920, 1080], fill: "#1b1e26" });
svg("summit.svg", { at: [0, -80], share: 45 })
    .enter("draw", { length: 1.8 });
text("Higher every day", { start: 1.6, length: 3.4, at: [0, 330], size: 70, weight: 600, color: "#e8e4da" })
    .enter("rise", { by: "word", length: 0.6 });
