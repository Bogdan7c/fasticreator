//! Внешний вид клипа: параметры, которые крутит инспектор.
//! Стиль не знает про время и идентификаторы: скорость и диапазоны живут в самом клипе.

mod edits;

pub use edits::StyleEdit;

use crate::model::inherit::{Inherit, Way};
use crate::model::project::LaidArea;
use crate::model::weight::weighs;
// Импортируем размер проекта: выравнивание обязано считать реальные границы кадра.
use crate::model::keyframe::StyleParameter;
use crate::model::mask::MaskVector;
use crate::model::{blend::BlendMode, detail::DetailCare, settings::FrameSize};

// Максимальная доля объекта, которую разрешено убрать с одной пары противоположных краёв.
// Небольшой остаток гарантирует, что crop никогда не создаёт вырожденную геометрию.
const MAX_CROP_SUM: f32 = 0.95;

// Какая сторона кадра проекта становится границей объекта при выравнивании.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectAlignment {
    // Левая граница объекта касается левой границы проекта.
    Left,
    // Центры объекта и проекта совпадают по горизонтали.
    Center,
    // Правая граница объекта касается правой границы проекта.
    Right,
    // Верхняя граница объекта касается верхней границы проекта.
    Top,
    // Центры объекта и проекта совпадают по вертикали.
    Middle,
    // Нижняя граница объекта касается нижней границы проекта.
    Bottom,
}

// Нормированные отступы crop от исходного прямоугольника объекта.
// Значения находятся в диапазоне 0..1 и не зависят от разрешения исходного медиа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropInsets {
    // Доля, убранная слева.
    left: f32,
    // Доля, убранная справа.
    right: f32,
    // Доля, убранная сверху.
    top: f32,
    // Доля, убранная снизу.
    bottom: f32,
}

essence::essence! {
    struct CropInsets { left, right, top, bottom }
}

/// Край кадра, который подрезают.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl CropInsets {
    // Crop без вырезания: весь объект остаётся видимым.
    pub const NONE: Self = Self {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
    };

    // Собираем корректный crop и сохраняем ненулевую область по обеим осям.
    pub fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        // Неразумное число из файла или указателя не должно попадать в модель.
        let left = normalized_crop_value(left);
        // Неразумное число из файла или указателя не должно попадать в модель.
        let right = normalized_crop_value(right);
        // Неразумное число из файла или указателя не должно попадать в модель.
        let top = normalized_crop_value(top);
        // Неразумное число из файла или указателя не должно попадать в модель.
        let bottom = normalized_crop_value(bottom);
        // Горизонтальную пару ограничиваем вместе: край не может съесть весь объект.
        let (left, right) = limit_crop_pair(left, right);
        // Вертикальную пару ограничиваем тем же правилом.
        let (top, bottom) = limit_crop_pair(top, bottom);
        // Возвращаем единственное валидное представление crop.
        Self {
            left,
            right,
            top,
            bottom,
        }
    }

    /// Сдвигает один край. Он упирается в противоположный, а тот стоит на месте.
    pub fn with_edge(mut self, edge: CropEdge, value: f32) -> Self {
        let (moved, opposite) = match edge {
            CropEdge::Left => (&mut self.left, self.right),
            CropEdge::Right => (&mut self.right, self.left),
            CropEdge::Top => (&mut self.top, self.bottom),
            CropEdge::Bottom => (&mut self.bottom, self.top),
        };
        *moved = normalized_crop_value(value).min((MAX_CROP_SUM - opposite).max(0.0));
        self
    }

    pub const fn edge(self, edge: CropEdge) -> f32 {
        match edge {
            CropEdge::Left => self.left,
            CropEdge::Right => self.right,
            CropEdge::Top => self.top,
            CropEdge::Bottom => self.bottom,
        }
    }

    // Отдаём долю, вырезанную слева.
    pub const fn left(self) -> f32 {
        self.left
    }

    // Отдаём долю, вырезанную справа.
    pub const fn right(self) -> f32 {
        self.right
    }

    // Отдаём долю, вырезанную сверху.
    pub const fn top(self) -> f32 {
        self.top
    }

    // Отдаём долю, вырезанную снизу.
    pub const fn bottom(self) -> f32 {
        self.bottom
    }
}

// Приводим одну величину crop к диапазону без NaN и бесконечностей.
fn normalized_crop_value(value: f32) -> f32 {
    // Неконечное значение не описывает геометрию, поэтому становится пустым crop.
    if !value.is_finite() {
        return 0.0;
    }
    // Один край не может выйти за пределы исходного объекта.
    value.clamp(0.0, MAX_CROP_SUM)
}

/// На столько сумма двух округлённых долей расходится с точной.
const CROP_ROUNDING: f32 = 4.0 * f32::EPSILON;

// Ограничиваем противоположные стороны пропорционально, сохраняя положение crop.
fn limit_crop_pair(first: f32, second: f32) -> (f32, f32) {
    // Сумма уже оставляет видимую область. Пара, которую ограничили раньше, превышает предел разве что на округление: второй
    // раз её не трогают, иначе из файла вернулись бы другие числа.
    if first + second <= MAX_CROP_SUM + CROP_ROUNDING {
        return (first, second);
    }
    // Масштабируем обе стороны одинаково: drag не перескакивает на противоположный край.
    let factor = MAX_CROP_SUM / (first + second);
    // Возвращаем пару с гарантированно положительной видимой шириной или высотой.
    (first * factor, second * factor)
}

// Параметры внешнего вида клипа: то, что крутит инспектор, принадлежит клипу.
// Скорости здесь нет: она меняет отображение времени, поэтому живёт в `Clip`.
#[derive(Debug, Clone, PartialEq)]
// Объявляем публичную структуру стиля клипа.
pub struct ClipStyle {
    // Масштаб клипа в процентах из раздела Видео.
    pub scale: f32,
    // Независимый масштаб по Y; при uniform mode он синхронизирован со `scale`.
    pub(crate) scale_y: f32,
    // Горизонтальная позиция клипа в пикселях кадра проекта.
    pub pos_x: f32,
    // Вертикальная позиция клипа в пикселях кадра проекта.
    pub pos_y: f32,
    /// Точка, вокруг которой клип растёт и вертится: от его середины, в пикселях проекта, пока клип
    /// не увеличен и не повёрнут. Место клипа от неё не зависит: оно говорит, где середина стоит в
    /// покое, поэтому сдвиг точки сам по себе картинку не трогает.
    pub pivot: MaskVector,
    /// Место анимируется двумя отдельными ручками, а не одним путём.
    pub separate_axes: bool,
    // Поворот клипа в градусах.
    pub rotation: f32,
    // Прозрачность клипа в процентах.
    pub opacity: f32,
    // Равномерный масштаб (пропорции закрыты).
    pub uniform_scale: bool,
    // Нормированные границы вырезания; crop не изменяет диапазон клипа на timeline.
    pub(crate) crop: CropInsets,
    // Громкость клипа в процентах.
    pub volume: f32,
    /// Как цвет клипа смешивается с тем, что под ним.
    pub blend: BlendMode,
    // Стабилизация кадра.
    pub stabilize: bool,
    /// Сколько шума убрать, в процентах. Ноль — картинка как снята, а остальное возвращает часть зерна.
    pub denoise: u8,
    /// Какие детали прибавить материалу.
    pub detail: DetailCare,
    // Автоматический рефрейминг.
    pub auto_reframe: bool,
}

essence::essence! {
    struct ClipStyle {
        scale, scale_y, pos_x, pos_y, pivot, separate_axes, rotation, opacity, uniform_scale, crop,
        blend, stabilize, denoise, detail, auto_reframe,
    }
    apart {
        volume: "это звук",
    }
}

impl Inherit for ClipStyle {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match way {
            Way::Look => now.with_changes(then, self),
            Way::Edits => now
                .settled_on(then)
                .with_changes(then, &self.settled_on(then)),
        }
    }
}

/// Ближе этого, в точках проекта, место прежнее. Середину титра меряют заново после каждой правки, и последний знак у места
/// и точки вращения дрожит.
const SAME_PLACE: f32 = 1e-3;

// Реализация намеренных операций над transform: UI не должен знать внутреннее хранение crop и Y-масштаба.
impl ClipStyle {
    /// Этот же вид без дрожи округления: где место стоит там же, что в `before`, оно ему и равно. По нему судят, кто что
    /// записал, и по нему же сводят две правки: иначе одному последний знак показался бы чужой правкой, а другому нет.
    #[must_use]
    pub(crate) fn settled_on(&self, before: &Self) -> Self {
        let place = |own: f32, was: f32| {
            if (own - was).abs() < SAME_PLACE {
                was
            } else {
                own
            }
        };
        let is_same_pivot = self.pivot.minus(before.pivot).length() < SAME_PLACE;
        Self {
            pos_x: place(self.pos_x, before.pos_x),
            pos_y: place(self.pos_y, before.pos_y),
            pivot: if is_same_pivot {
                before.pivot
            } else {
                self.pivot
            },
            ..self.clone()
        }
    }

    /// Этот же стиль, в котором значения, отличающиеся у `before` и `after`, взяты из `after`.
    pub(crate) fn with_changes(&self, before: &Self, after: &Self) -> Self {
        fn pick<T: Clone + PartialEq>(own: &T, before: &T, after: &T) -> T {
            let source = if before == after { own } else { after };
            source.clone()
        }
        // Перечислены все поля: забытое новое поле не соберётся.
        Self {
            scale: pick(&self.scale, &before.scale, &after.scale),
            scale_y: pick(&self.scale_y, &before.scale_y, &after.scale_y),
            pos_x: pick(&self.pos_x, &before.pos_x, &after.pos_x),
            pos_y: pick(&self.pos_y, &before.pos_y, &after.pos_y),
            pivot: pick(&self.pivot, &before.pivot, &after.pivot),
            separate_axes: pick(
                &self.separate_axes,
                &before.separate_axes,
                &after.separate_axes,
            ),
            rotation: pick(&self.rotation, &before.rotation, &after.rotation),
            opacity: pick(&self.opacity, &before.opacity, &after.opacity),
            uniform_scale: pick(
                &self.uniform_scale,
                &before.uniform_scale,
                &after.uniform_scale,
            ),
            crop: pick(&self.crop, &before.crop, &after.crop),
            volume: pick(&self.volume, &before.volume, &after.volume),
            blend: pick(&self.blend, &before.blend, &after.blend),
            stabilize: pick(&self.stabilize, &before.stabilize, &after.stabilize),
            denoise: pick(&self.denoise, &before.denoise, &after.denoise),
            detail: pick(&self.detail, &before.detail, &after.detail),
            auto_reframe: pick(
                &self.auto_reframe,
                &before.auto_reframe,
                &after.auto_reframe,
            ),
        }
    }

    /// Все ли ручки — числа: «не число» в файл проекта не записать.
    pub fn is_finite(&self) -> bool {
        let mut knobs = StyleParameter::ALL.into_iter();
        knobs.all(|knob| knob.read(self).is_finite())
            && self.scale_y.is_finite()
            && self.pivot.is_finite()
    }

    /// Где в кадре точка, вокруг которой клип растёт и вертится. Сама она при этом неподвижна.
    pub fn pivot_place(&self) -> MaskVector {
        MaskVector::new(self.pos_x, self.pos_y).plus(self.pivot)
    }

    /// Ставит эту точку в `place`: клип едет вместе с ней.
    pub fn put_pivot(&mut self, place: MaskVector) {
        let corner = place.minus(self.pivot);
        (self.pos_x, self.pos_y) = (corner.x, corner.y);
    }

    /// Где на экране середина клипа. С точкой вращения в стороне это не то же, что его место.
    pub fn middle(&self) -> MaskVector {
        self.pivot_place().minus(self.grown_pivot())
    }

    /// Ставит середину клипа в `place`.
    pub fn put_middle(&mut self, place: MaskVector) {
        self.put_pivot(place.plus(self.grown_pivot()));
    }

    /// Где на экране точка клипа `place`, заданная от его середины, пока он не увеличен и не повёрнут.
    pub fn on_frame(&self, place: MaskVector) -> MaskVector {
        self.middle().plus(self.grown(place))
    }

    /// И обратно: какая точка клипа стоит на экране в `place`.
    pub fn untouched(&self, place: MaskVector) -> MaskVector {
        let MaskVector { x, y } = place.minus(self.middle()).turned(-self.rotation);
        MaskVector::new(x * 100.0 / self.scale_x(), y * 100.0 / self.scale_y())
    }

    fn grown_pivot(&self) -> MaskVector {
        self.grown(self.pivot)
    }

    fn grown(&self, MaskVector { x, y }: MaskVector) -> MaskVector {
        let grown = MaskVector::new(x * self.scale_x() / 100.0, y * self.scale_y() / 100.0);
        grown.turned(self.rotation)
    }

    // Возвращаем фактический масштаб по X в процентах.
    pub const fn scale_x(&self) -> f32 {
        self.scale
    }

    // Возвращаем фактический масштаб по Y, учитывая включённое сохранение пропорций.
    pub const fn scale_y(&self) -> f32 {
        if self.uniform_scale {
            self.scale
        } else {
            self.scale_y
        }
    }

    // Устанавливаем оба масштаба с одной проверкой конечности и допустимого диапазона.
    pub fn set_scale_axes(&mut self, scale_x: f32, scale_y: f32) {
        // Масштаб не бывает отрицательным или бесконечным: UI и mapping получают валидную геометрию.
        self.scale = normalized_scale(scale_x);
        // При uniform mode значение X — единственный источник истины для обеих осей.
        self.scale_y = if self.uniform_scale {
            self.scale
        } else {
            normalized_scale(scale_y)
        };
    }

    /// Увеличивает клип в `times` раз по обеим осям, как бы они ни были растянуты.
    pub fn grow(&mut self, times: f32) {
        self.scale *= times;
        self.scale_y *= times;
    }

    // Включаем или выключаем сохранение пропорций без неожиданного визуального скачка.
    pub fn set_uniform_scale(&mut self, uniform_scale: bool) {
        // Включение uniform mode выбирает текущую X-ось как явное значение инспектора.
        if uniform_scale {
            self.scale_y = self.scale;
        }
        // Сохраняем выбранную семантику для последующих canvas-жестов и файла проекта.
        self.uniform_scale = uniform_scale;
    }

    // Отдаём crop как самостоятельное доменное значение, а не четыре несвязанных числа.
    pub const fn crop(&self) -> CropInsets {
        self.crop
    }

    // Заменяем crop только валидированным значением, не меняя timeline range или source offset.
    pub fn set_crop(&mut self, crop: CropInsets) {
        // `CropInsets` уже сохранил положительную видимую область по обеим осям.
        self.crop = crop;
    }

    /// Ставит клип к выбранной границе или середине кадра. И рамка `area`, и нарисованное `drawn`
    /// отсчитаны от середины клипа, пока он не увеличен и не повёрнут.
    ///
    /// К границе прижимается само нарисованное: повёрнутая звезда касается её лучом, а не углом
    /// рамки. А в середину встаёт середина рамки: она же и середина фигуры, и звезда не съезжает от
    /// того, что нижние лучи короче верхнего.
    pub fn align_to_frame(
        &mut self,
        alignment: ObjectAlignment,
        frame: FrameSize,
        area: LaidArea,
        drawn: &[MaskVector],
    ) {
        let bounds = match alignment {
            ObjectAlignment::Center | ObjectAlignment::Middle => {
                LaidArea::around(area.corners().map(|corner| self.on_frame(corner)))
            }
            _ => LaidArea::around(drawn.iter().map(|point| self.on_frame(*point))),
        };
        let Some(bounds) = bounds else {
            return;
        };
        let half = bounds.size.times(0.5);
        let (low, high) = (bounds.center.minus(half), bounds.center.plus(half));
        // Половина кадра — проектная координата края, а не константа конкретного разрешения.
        let half_width = frame.width() as f32 * 0.5;
        // Половина кадра — проектная координата края, а не константа конкретного разрешения.
        let half_height = frame.height() as f32 * 0.5;
        // Смещаем объект ровно настолько, чтобы его реальная граница оказалась в цели.
        match alignment {
            ObjectAlignment::Left => self.pos_x += -half_width - low.x,
            ObjectAlignment::Center => self.pos_x -= bounds.center.x,
            ObjectAlignment::Right => self.pos_x += half_width - high.x,
            ObjectAlignment::Top => self.pos_y += -half_height - low.y,
            ObjectAlignment::Middle => self.pos_y -= bounds.center.y,
            ObjectAlignment::Bottom => self.pos_y += half_height - high.y,
        }
    }
}

// Приводим масштаб к диапазону, который остаётся различимым и не вырождает объект.
fn normalized_scale(value: f32) -> f32 {
    // Неконечное значение не может стать размером объекта.
    if !value.is_finite() {
        return 100.0;
    }
    // Нулевой площади предел не допускает.
    StyleParameter::Scale.described().limits().clamp(value)
}

// Реализация нейтрального стиля: то, что видит свежий клип.
impl Default for ClipStyle {
    // Возвращаем параметры по умолчанию.
    fn default() -> Self {
        // Собираем структуру со спокойными значениями.
        Self {
            // Полный размер без масштабирования.
            scale: 100.0,
            // Независимая Y-ось по умолчанию совпадает с X.
            scale_y: 100.0,
            // Позиция в центре кадра.
            pos_x: 0.0,
            pos_y: 0.0,
            // Без поворота.
            pivot: MaskVector::ZERO,
            separate_axes: false,
            // Без поворота.
            rotation: 0.0,
            // Полная непрозрачность.
            opacity: 100.0,
            // Пропорции закрыты, как на референсе.
            uniform_scale: true,
            // Новый клип не обрезает исходный объект.
            crop: CropInsets::NONE,
            // Полная громкость.
            volume: 100.0,
            // Нейтральная цветокоррекция.
            // Смешивание включено как на референсе.
            blend: BlendMode::Normal,
            // Тяжёлые эффекты выключены.
            stabilize: false,
            denoise: 0,
            detail: DetailCare::default(),
            auto_reframe: false,
        }
    }
}

weighs!(ClipStyle {
    heap: [],
    lists: [],
    plain: [
        scale,
        scale_y,
        pos_x,
        pos_y,
        pivot,
        separate_axes,
        rotation,
        opacity,
        uniform_scale,
        crop,
        volume,
        blend,
        stabilize,
        denoise,
        detail,
        auto_reframe
    ],
    shared: [],
});

// Тесты transform-инвариантов живут рядом с владельцем модели, а не с painter-ом.
#[cfg(test)]
mod tests {
    use super::*;

    // Удобно создаём настоящий размер проекта без повторения unwrap в проверках.
    fn frame() -> FrameSize {
        FrameSize::new(1_920, 1_080).expect("test frame is valid")
    }

    #[test]
    fn a_crop_edge_stops_at_the_opposite_one() {
        let crop = CropInsets::new(0.6, 0.0, 0.0, 0.3);
        let crop = crop.with_edge(CropEdge::Right, 0.8);
        assert_eq!(crop.left(), 0.6);
        assert!((crop.right() - (MAX_CROP_SUM - 0.6)).abs() < 1e-6);
        let crop = crop.with_edge(CropEdge::Top, 0.2);
        assert_eq!((crop.top(), crop.bottom()), (0.2, 0.3));
        assert_eq!(crop.with_edge(CropEdge::Top, f32::NAN).top(), 0.0);
    }

    #[test]
    fn crop_keeps_a_visible_area_when_opposite_handles_cross() {
        let crop = CropInsets::new(0.9, 0.9, 0.8, 0.8);
        assert!(crop.left() + crop.right() <= MAX_CROP_SUM);
        assert!(crop.top() + crop.bottom() <= MAX_CROP_SUM);
    }

    /// Каждое открытие файла собирает вырез заново: у предела он не должен ползти.
    #[test]
    fn a_crop_at_the_limit_stands_still() {
        for step in 0..=1000 {
            let first = MAX_CROP_SUM * step as f32 / 1000.0;
            let once = CropInsets::new(first, MAX_CROP_SUM - first, 0.9, step as f32 / 1000.0);
            let again = CropInsets::new(once.left(), once.right(), once.top(), once.bottom());
            assert_eq!(again, once, "{first}");
        }
    }

    #[test]
    fn uniform_scale_overrides_the_stored_independent_y_axis() {
        let mut style = ClipStyle::default();
        style.set_uniform_scale(false);
        style.set_scale_axes(150.0, 80.0);
        assert_eq!(style.scale_y(), 80.0);
        style.set_uniform_scale(true);
        assert_eq!(style.scale_y(), 150.0);
    }

    #[test]
    fn alignment_uses_rotated_object_bounds_instead_of_its_center() {
        let mut style = ClipStyle::default();
        style.set_scale_axes(50.0, 50.0);
        style.rotation = 45.0;
        let whole = LaidArea {
            center: MaskVector::ZERO,
            size: MaskVector::new(1920.0, 1080.0),
        };
        style.align_to_frame(ObjectAlignment::Left, frame(), whole, &whole.corners());
        assert!((left_of(&style, whole) + 960.0).abs() < 0.01);
        assert_ne!(
            style.pos_x, -960.0,
            "object is not merely centred on the frame edge"
        );
    }
    fn left_of(style: &ClipStyle, area: LaidArea) -> f32 {
        let corners = area.corners().map(|corner| style.on_frame(corner).x);
        corners.into_iter().fold(f32::INFINITY, f32::min)
    }

    /// К краю встаёт то, что у клипа видно, а не прямоугольник во весь кадр.
    #[test]
    fn a_small_picture_reaches_the_edge() {
        let mut style = ClipStyle::default();
        style.set_scale_axes(200.0, 200.0);
        let letters = LaidArea {
            center: MaskVector::new(10.0, 0.0),
            size: MaskVector::new(300.0, 80.0),
        };
        style.align_to_frame(ObjectAlignment::Left, frame(), letters, &letters.corners());
        assert!((left_of(&style, letters) + 960.0).abs() < 0.01);
        style.align_to_frame(ObjectAlignment::Top, frame(), letters, &letters.corners());
        assert_eq!(style.on_frame(letters.corners()[0]).y, -540.0);
    }
}
