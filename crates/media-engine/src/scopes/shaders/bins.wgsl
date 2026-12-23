// Как лежат счётчики приборов. Этот текст стоит в начале всех шейдеров приборов.
const COLUMNS = 512u;
const LEVELS = 256u;
// Красный, зелёный, синий и яркость.
const PLANES = 4u;
// Волна: сколько точек столбца имеют такой уровень.
const WAVE = 0u;
// Векторскоп: сторона квадрата тоже LEVELS.
const VECTOR = COLUMNS * LEVELS * PLANES;
const HISTOGRAM = VECTOR + LEVELS * LEVELS;
// Пересвеченные, провалившиеся и все посчитанные точки по столбцам.
const MARKS = HISTOGRAM + LEVELS * PLANES;
// Они же за весь кадр.
const TOTALS = MARKS + COLUMNS * 3u;
// Где у столбца начинается и кончается след: по два числа на цвет.
const EDGES = TOTALS + 3u;
// Края столбца, в который не попало ни одной точки.
const NO_EDGE = -1.0;

const LUMA = vec3f(0.2126, 0.7152, 0.0722);

fn wave_bin(plane: u32, column: u32, level: u32) -> u32 {
    return WAVE + (plane * COLUMNS + column) * LEVELS + level;
}

fn edge_place(plane: u32, column: u32) -> u32 {
    return EDGES + (plane * COLUMNS + column) * 2u;
}

// Шагов цветности чётное число: у серого есть свой счётчик, ровно посередине.
const TINT_STEPS = 254.0;

// Цветность сигнала: по горизонтали синий, по вертикали красный, от -0.5 до 0.5.
fn chroma(color: vec3f) -> vec2f {
    let luma = dot(color, LUMA);
    return vec2f((color.b - luma) / 1.8556, (color.r - luma) / 1.5748);
}
