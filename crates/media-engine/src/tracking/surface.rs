//! Плоскость предмета: как лежат на экране четыре угла его рамки. Обычное движение знает только
//! сдвиг, размер и поворот, а этикетка, вывеска или экран телефона ещё и наклоняются к камере.
//!
//! Плоскость ищется по тем же приметным точкам, что и движение. Когда точек мало или предмет не
//! плоский, прежний наклон едет вместе с обычным движением: углы не прыгают.
use super::motion::{Motion, Pair};
use projection::{Projection, Quad};

/// Меньше точек наклон не задают: ответ был бы подогнан под случайные промахи.
const LEAST_POINTS: usize = 14;
/// Какая часть узнанных точек обязана лежать на плоскости, иначе предмет не плоский.
const LEAST_SHARE: f64 = 0.45;
/// Какая часть точек, обычных для этого вида, обязана сойтись. Когда предмет повернулся ребром,
/// горстка случайных совпадений тоже складывается в плоскость, но в чужую.
const USUAL_SHARE: f64 = 0.3;
/// Столько кадров подряд наклон можно не подтверждать: смаз от рывка камеры короче.
const PATIENCE: u32 = 4;
/// Из скольких видов может состоять цепочка от первого кадра до нынешнего, чтобы углам ещё можно было
/// верить. Каждый новый вид запоминают по прежнему, и погрешность в цепочке копится незаметно.
const LONGEST_CHAIN: u32 = 6;
/// Сколько раз уточняем ответ. Допуск за это время сужается от широкого к обычному.
const PASSES: usize = 8;
const WIDEST: f64 = 4.0;
/// Обычный промах точки на хорошем видео, в пикселях.
const NOISE: f64 = 0.3;
/// На сколько плоскость обычно меняется за кадр, в долях половины предмета. Держит ответ там, где
/// точки сами его не задают, а когда их достаточно, ни на что не влияет.
const USUAL_CHANGE: f64 = 0.05;
/// Во сколько раз площадь плоскости может отличаться от площади по обычному движению. Плоскость
/// ребром к камере сжимается почти в линию, и верить её углам уже нельзя.
const SMALLEST_AREA: f64 = 0.12;
const LARGEST_AREA: f64 = 4.0;
/// Во сколько раз ближний край может быть крупнее дальнего.
const STEEPEST: f64 = 6.0;
/// Во сколько раз шире обычного допуск для предмета, который не совсем плоский: пробуем по порядку.
const CURVED: [f64; 3] = [2.0, 4.0, 8.0];
/// Средняя плоскость подтягивает углы понемногу: за кадр не дальше такой доли предмета. Настоящий
/// увод уходит за секунду, а случайно сошедшиеся точки одного кадра почти незаметны.
const LARGEST_PULL: f64 = 0.006;
/// Чисел у плоскости.
const UNKNOWNS: usize = 8;

/// Плоскость предмета от первого кадра до нынешнего.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Surface {
    /// Рамка в первом кадре.
    home: Quad,
    /// Первый кадр → нынешний.
    plane: Projection,
    /// Сколько кадров подряд наклон никто не подтвердил.
    unconfirmed: u32,
    /// Сколько видов отделяет углы от первого кадра. Ноль — они сверены с ним самим.
    links: u32,
}

/// Вид предмета, по которому уточняют наклон.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Flat {
    /// Первый кадр → кадр, в котором вид запомнили.
    plane: Projection,
    /// Больше всего точек, которые вместе ложились на плоскость. Ноль — вид ещё не сравнивали.
    usual: usize,
    /// Был ли наклон подтверждён, когда вид запомнили. Если нет, точки такого вида подтверждают
    /// только сами себя: углы по ним едут ровно, но, возможно, не там.
    is_anchored: bool,
    /// Сколько видов отделяет этот от первого кадра.
    links: u32,
}

impl Flat {
    /// Вид из первого кадра: углы на нём поставил человек.
    pub(super) const fn first() -> Self {
        Self {
            plane: Projection::STILL,
            usual: 0,
            is_anchored: true,
            links: 0,
        }
    }
}

impl Surface {
    pub(super) const fn new(home: Quad) -> Self {
        Self {
            home,
            plane: Projection::STILL,
            unconfirmed: 0,
            links: 0,
        }
    }

    /// Можно ли верить углам в этом кадре.
    pub(super) const fn is_sure(&self) -> bool {
        self.is_confirmed() && self.links <= LONGEST_CHAIN
    }

    /// Подтверждён ли наклон хоть каким-то видом.
    const fn is_confirmed(&self) -> bool {
        self.unconfirmed <= PATIENCE
    }

    /// Плоскость для вида, который запоминают сейчас.
    pub(super) const fn flat(&self) -> Flat {
        Flat {
            plane: self.plane,
            usual: 0,
            is_anchored: self.is_confirmed(),
            links: self.links.saturating_add(1),
        }
    }

    /// Предмет переставили туда, где его видит нейросеть. Как он там наклонён, никто не знает.
    pub(super) const fn doubt(&mut self) {
        self.unconfirmed = PATIENCE + 1;
    }

    /// Начинается новый кадр: наклон на нём ещё не подтверждён.
    pub(super) const fn begin_frame(&mut self) {
        self.unconfirmed = self.unconfirmed.saturating_add(1);
    }

    pub(super) const fn plane(&self) -> &Projection {
        &self.plane
    }

    /// Где углы рамки теперь.
    pub(super) fn corners(&self) -> Quad {
        // Каждая принятая плоскость уже проверена: её углы на экране есть.
        self.plane.apply_quad(&self.home).unwrap_or(self.home)
    }

    /// Предмет сдвинулся, а новых сведений о наклоне нет: прежний наклон едет вместе с ним.
    pub(super) fn carry(&mut self, from: &Motion, to: &Motion) {
        if let Some(back) = from.back() {
            self.plane = self.plane.then(&back.then(to).projection());
        }
    }

    /// Уточняет плоскость по точкам вида `look`. `motion` — обычное движение от первого кадра: по
    /// нему видно, правдоподобен ли ответ. Отвечает, вышло ли.
    pub(super) fn refine(
        &mut self,
        look: &mut Flat,
        pairs: &[Pair],
        motion: &Motion,
        tolerance: f64,
    ) -> bool {
        let known = look.plane;
        let Some(back) = known.back() else {
            return false;
        };
        // Начинаем с прежнего наклона и, на случай если он неверен, с одного обычного движения.
        let guesses = [self.plane, motion.projection()].map(|plane| back.then(&plane));
        let Some(then) = known.apply_quad(&self.home) else {
            return false;
        };
        let fits = guesses
            .iter()
            .filter_map(|guess| fit(pairs, guess, &then, tolerance));
        let Some(best) = fits.max_by(|a, b| a.support.total_cmp(&b.support)) else {
            return false;
        };
        let plane = known.then(&best.plane);
        let is_enough = best.agreed >= LEAST_POINTS
            && best.agreed as f64 >= LEAST_SHARE * pairs.len() as f64
            && best.agreed as f64 >= USUAL_SHARE * look.usual as f64;
        let is_accepted = is_enough && self.is_plausible(&plane, motion);
        if is_accepted {
            look.usual = look.usual.max(best.agreed);
            self.plane = plane;
            if look.is_anchored {
                self.unconfirmed = 0;
                self.links = look.links;
            }
        }
        is_accepted
    }

    /// Держит углы за вид из первого кадра. Если предмет не совсем плоский, его точки на одну
    /// плоскость точно не ложатся; тогда берём среднюю по ним. Она стоит с небольшой ошибкой, зато
    /// та не копится: без опоры на первый кадр углы понемногу уползли бы.
    pub(super) fn hold(
        &mut self,
        first: &mut Flat,
        pairs: &[Pair],
        motion: &Motion,
        tolerance: f64,
    ) -> bool {
        if self.refine(first, pairs, motion, tolerance) {
            return true;
        }
        let before = *self;
        let mut widths = CURVED.iter();
        if !widths.any(|width| self.refine(first, pairs, motion, tolerance * width)) {
            return false;
        }
        let (was, wanted) = (before.corners(), self.corners());
        let longest = was.sides().into_iter().fold(0.0, f64::max);
        let away = was.0.iter().zip(&wanted.0);
        let farthest = away
            .map(|(was, wanted)| (was[0] - wanted[0]).hypot(was[1] - wanted[1]))
            .fold(0.0, f64::max);
        let share = (longest * LARGEST_PULL / farthest.max(f64::EPSILON)).min(1.0);
        let corners = std::array::from_fn(|index| {
            [0, 1].map(|axis| {
                let (was, wanted) = (was.0[index][axis], wanted.0[index][axis]);
                was + (wanted - was) * share
            })
        });
        let Some(plane) = Projection::between(&self.home, &Quad(corners)) else {
            *self = before;
            return false;
        };
        self.plane = plane;
        true
    }

    /// Может ли прямая рамка так выглядеть, и не противоречит ли она размеру предмета.
    fn is_plausible(&self, plane: &Projection, motion: &Motion) -> bool {
        let Some(corners) = plane.apply_quad(&self.home) else {
            return false;
        };
        let expected = self.home.area() * motion.scale() * motion.scale();
        let share = corners.area() / expected.max(f64::EPSILON);
        let depths = self.home.0.map(|corner| plane.depth(corner));
        let nearest = depths.into_iter().fold(f64::INFINITY, f64::min);
        let farthest = depths.into_iter().fold(0.0, f64::max);
        corners.is_visible_plane()
            && (SMALLEST_AREA..=LARGEST_AREA).contains(&share)
            && farthest <= STEEPEST * nearest
    }
}

/// Как точки кадра переехали вместе с наклоном камеры. Обычное движение его не знает, и края
/// неподвижного фона с ним расходятся. `motion` — это движение, `size` — стороны кадра. `None` —
/// точек мало или наклон по ним не сложился.
pub(crate) fn lean_of_camera(
    pairs: &[Pair],
    motion: &Motion,
    size: [f64; 2],
    tolerance: f64,
) -> Option<Projection> {
    let [width, height] = size;
    let frame = Quad([[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]]);
    fit(pairs, &motion.projection(), &frame, tolerance).map(|fit| fit.plane)
}

struct Fit {
    plane: Projection,
    agreed: usize,
    /// Мягкое число согласных точек: близкая весит больше дальней.
    support: f64,
}

/// Плоскость, на которую ложится больше всего точек. Ищем поправку к `guess`: она близка к «ничего
/// не менять», поэтому счёт сходится за несколько шагов. `area` — где предмет был на старом кадре.
fn fit(pairs: &[Pair], guess: &Projection, area: &Quad, tolerance: f64) -> Option<Fit> {
    if pairs.len() < LEAST_POINTS {
        return None;
    }
    // Считаем в половинах предмета от его середины: тогда все числа одного порядка.
    let half = area.sides().into_iter().fold(0.0, f64::max) / 2.0;
    let middle = [0, 1].map(|axis| area.0.iter().map(|corner| corner[axis]).sum::<f64>() / 4.0);
    let back = guess.back()?;
    let local = |[x, y]: [f64; 2]| [(x - middle[0]) / half, (y - middle[1]) / half];
    // Сколько пикселей нового кадра в половине предмета.
    let shown = guess.apply_quad(area)?;
    let pixels = half * (shown.area() / area.area()).sqrt();
    let points: Vec<([f64; 2], [f64; 2])> = pairs
        .iter()
        .filter_map(|pair| Some((local(pair.before), local(back.apply(pair.after)?))))
        .collect();
    let mut change = [0.0; UNKNOWNS];
    let miss = |change: &[f64; UNKNOWNS], (from, to): &([f64; 2], [f64; 2])| {
        let shown = shifted(change, *from);
        (shown[0] - to[0]).hypot(shown[1] - to[1]) * pixels
    };
    for pass in 0..PASSES {
        // Последние проходы идут уже с обычным допуском.
        let narrowing = (pass as f64 / (PASSES - 3) as f64).min(1.0);
        let reach = tolerance * WIDEST.powf(1.0 - narrowing);
        change = improved(&change, &points, pixels, |point| {
            let share = miss(&change, point) / reach;
            (1.0 - share * share).max(0.0).powi(2)
        })?;
    }
    let shares = points.iter().map(|point| miss(&change, point) / tolerance);
    let (mut agreed, mut support) = (0, 0.0);
    for share in shares.filter(|share| *share < 1.0) {
        agreed += 1;
        support += 1.0 - share * share;
    }
    let into_local = Projection::from_rows([
        [1.0 / half, 0.0, -middle[0] / half],
        [0.0, 1.0 / half, -middle[1] / half],
        [0.0, 0.0, 1.0],
    ]);
    let [a, b, c, d, e, f, g, h] = change;
    let step = Projection::from_rows([[1.0 + a, b, c], [d, 1.0 + e, f], [g, h, 1.0]]);
    let plane = into_local.then(&step).then(&into_local.back()?).then(guess);
    Some(Fit {
        plane,
        agreed,
        support,
    })
}

/// Точка после поправки `change`.
fn shifted(change: &[f64; UNKNOWNS], [x, y]: [f64; 2]) -> [f64; 2] {
    let [a, b, c, d, e, f, g, h] = change;
    let depth = 1.0 + g * x + h * y;
    [
        (x + a * x + b * y + c) / depth,
        (y + d * x + e * y + f) / depth,
    ]
}

/// Один шаг Гаусса — Ньютона: поправка, при которой сумма взвешенных промахов меньше. `None` —
/// точки ничего не задают или поправка увела часть предмета за горизонт.
fn improved(
    change: &[f64; UNKNOWNS],
    points: &[([f64; 2], [f64; 2])],
    pixels: f64,
    weight: impl Fn(&([f64; 2], [f64; 2])) -> f64,
) -> Option<[f64; UNKNOWNS]> {
    // Правдоподобность: промах меряем обычным шумом точки, поправку — обычным движением за кадр.
    let trust = (pixels / NOISE).powi(2);
    let hold = 1.0 / (USUAL_CHANGE * USUAL_CHANGE);
    let mut table = [[0.0; UNKNOWNS + 1]; UNKNOWNS];
    for (index, row) in table.iter_mut().enumerate() {
        row[index] = hold;
        row[UNKNOWNS] = -hold * change[index];
    }
    for point in points {
        let weight = weight(point) * trust;
        if weight <= 0.0 {
            continue;
        }
        let ([x, y], to) = *point;
        let depth = 1.0 + change[6] * x + change[7] * y;
        let shown = shifted(change, [x, y]);
        let slopes = [
            [x, y, 1.0, 0.0, 0.0, 0.0, -shown[0] * x, -shown[0] * y],
            [0.0, 0.0, 0.0, x, y, 1.0, -shown[1] * x, -shown[1] * y],
        ];
        for (axis, slope) in slopes.iter().enumerate() {
            let slope = slope.map(|part| part / depth);
            let miss = to[axis] - shown[axis];
            for (row, along) in table.iter_mut().zip(slope) {
                for (cell, across) in row.iter_mut().zip(slope) {
                    *cell += weight * along * across;
                }
                row[UNKNOWNS] += weight * along * miss;
            }
        }
    }
    let step = solve(table)?;
    let next = std::array::from_fn(|index| change[index] + step[index]);
    // Глубина в самом дальнем углу предмета обязана остаться больше нуля.
    let steepness = next[6].abs() + next[7].abs();
    (steepness < 0.95).then_some(next)
}

/// Решает систему уравнений исключением Гаусса с выбором наибольшего.
fn solve(mut table: [[f64; UNKNOWNS + 1]; UNKNOWNS]) -> Option<[f64; UNKNOWNS]> {
    for column in 0..UNKNOWNS {
        let largest = (column..UNKNOWNS)
            .max_by(|a, b| table[*a][column].abs().total_cmp(&table[*b][column].abs()))?;
        table.swap(column, largest);
        let lead = table[column];
        if !lead[column].is_normal() {
            return None;
        }
        for (number, row) in table.iter_mut().enumerate() {
            if number != column {
                let share = row[column] / lead[column];
                row.iter_mut()
                    .zip(lead)
                    .for_each(|(cell, above)| *cell -= share * above);
            }
        }
    }
    Some(std::array::from_fn(|index| {
        table[index][UNKNOWNS] / table[index][index]
    }))
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
