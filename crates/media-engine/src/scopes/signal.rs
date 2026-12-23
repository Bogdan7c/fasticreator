//! Формулы приборов вне видеокарты: ими подписи и отметки попадают туда же, куда след.
//!
//! Шейдеры получают отсюда числа, а не держат свои копии.

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Последняя ступень восьми бит: дальше у кадра уже нет запаса.
pub const LAST_STEP: f32 = 1.5 / 255.0;
/// Поле с каждой стороны одной части парада, в долях её ширины.
pub const PARADE_MARGIN: f32 = 0.018;

/// Яркость сигнала BT.709.
pub fn luma(color: [f32; 3]) -> f32 {
    color.iter().zip(LUMA).map(|(it, weight)| it * weight).sum()
}

/// Цветность сигнала: синяя и красная, от -0,5 до 0,5.
pub fn chroma(color: [f32; 3]) -> [f32; 2] {
    let luma = luma(color);
    let [red, _, blue] = color;
    [(blue - luma) / 1.8556, (red - luma) / 1.5748]
}

/// Сигнал с такой яркостью и цветностью: обратна [`chroma`].
pub fn with_chroma(luma: f32, [blue, red]: [f32; 2]) -> [f32; 3] {
    let (red, blue) = (luma + 1.5748 * red, luma + 1.8556 * blue);
    let [red_share, green_share, blue_share] = LUMA;
    let green = (luma - red_share * red - blue_share * blue) / green_share;
    [red, green, blue]
}

/// Краска для отрезка яркости. Яркость вне отрезков остаётся серой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FalseColorStep {
    pub name: &'static str,
    pub from: f32,
    pub below: f32,
    pub color: [f32; 3],
}

/// Ступени, по которым выставляют экспозицию, не доверяя глазам.
pub const FALSE_COLOR_STEPS: [FalseColorStep; 6] = [
    step("black", 0.0, 0.02, [0.36, 0.16, 0.58]),
    step("deep shadow", 0.02, 0.06, [0.12, 0.30, 0.78]),
    step("middle gray", 0.38, 0.44, [0.22, 0.66, 0.30]),
    step("light skin", 0.54, 0.62, [0.93, 0.56, 0.62]),
    step("near white", 0.95, 0.99, [0.95, 0.84, 0.20]),
    step("burnt out", 0.99, 2.0, [0.88, 0.14, 0.12]),
];

const fn step(name: &'static str, from: f32, below: f32, color: [f32; 3]) -> FalseColorStep {
    FalseColorStep {
        name,
        from,
        below,
        color,
    }
}

/// Те же числа для шейдеров.
pub(super) fn wgsl() -> String {
    let steps: Vec<String> = FALSE_COLOR_STEPS
        .iter()
        .map(|step| {
            let [red, green, blue] = step.color;
            let (from, below) = (step.from, step.below);
            format!("FalseColorStep(vec3f({red:?}, {green:?}, {blue:?}), {from:?}, {below:?})")
        })
        .collect();
    format!(
        "const LAST_STEP = {LAST_STEP:?};\nconst PARADE_MARGIN = {PARADE_MARGIN:?};\n\
         struct FalseColorStep {{ color: vec3f, first: f32, below: f32 }}\n\
         const FALSE_COLOR_STEPS = array<FalseColorStep, {}>({});\n",
        steps.len(),
        steps.join(", "),
    )
}
