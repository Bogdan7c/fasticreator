//! Ручка: что она значит, в каких пределах ходит и когда видна.
use crate::{
    CurveKnob, FormKnob, Gradient, Grid, Id, KnobScope, KnobValue, RangeKnob, TonesKnob,
    WarperKnob, WheelKnob,
};

/// Поле структуры `Params`, в которое попадает ручка: в WGSL нет имён с дефисом.
pub(crate) fn field_of(id: Id) -> String {
    id.as_str().replace('-', "_")
}

/// Одна ручка: эффекта, клипа, маски или титра.
#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    pub(crate) id: Id,
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) page: Option<String>,
    pub(crate) group: Option<String>,
    pub(crate) kind: KnobKind,
    pub(crate) interpolation: Interpolation,
    pub(crate) shown_when: Vec<Visibility>,
    pub(crate) scope: Option<KnobScope>,
}

impl Knob {
    pub const fn id(&self) -> Id {
        self.id
    }

    /// Поле структуры `Params`, в которое попадает ручка.
    pub fn field(&self) -> String {
        field_of(self.id)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Что изменится на картинке: идёт в подсказку, документацию и агенту.
    pub fn about(&self) -> &str {
        &self.about
    }

    /// Вкладка, на которой ручка стоит. `None` — она видна на всех.
    pub fn page(&self) -> Option<&str> {
        self.page.as_deref()
    }

    /// Раздел, вместе с которым ручка сворачивается.
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// Та же ручка внутри раздела `group`.
    #[must_use]
    pub fn in_group(mut self, group: &str) -> Self {
        self.group = Some(group.to_owned());
        self
    }

    /// Та же ручка, но не общая, а чья-то: со своим постоянным именем и названием.
    #[must_use]
    pub fn called(mut self, id: Id, name: &str) -> Self {
        self.id = id;
        self.name = name.to_owned();
        self
    }

    /// Ручка со списком, который составила сама программа. Меняется скачком.
    pub fn choice(id: Id, name: &str, choice: Choice) -> Self {
        Self {
            id,
            name: name.to_owned(),
            about: String::new(),
            page: None,
            group: None,
            kind: KnobKind::Choice(choice),
            interpolation: Interpolation::Step,
            shown_when: Vec::new(),
            scope: None,
        }
    }

    /// Та же ручка отдельно от соседей: без вкладки, раздела и условий показа, которых рядом с ней нет.
    #[must_use]
    pub fn on_its_own(mut self) -> Self {
        self.page = None;
        self.group = None;
        self.shown_when.clear();
        self
    }

    pub const fn kind(&self) -> &KnobKind {
        &self.kind
    }

    pub const fn interpolation(&self) -> Interpolation {
        self.interpolation
    }

    pub fn shown_when(&self) -> &[Visibility] {
        &self.shown_when
    }

    /// На каком приборе видно работу ручки. `None` — автор эффекта не сказал.
    pub const fn scope(&self) -> Option<KnobScope> {
        self.scope
    }

    /// Заводское значение.
    pub fn default(&self) -> KnobValue {
        match &self.kind {
            KnobKind::Number(number) => KnobValue::Number(number.default),
            KnobKind::Flag { default } => KnobValue::Flag(*default),
            KnobKind::Choice(choice) => KnobValue::Choice(choice.default),
            KnobKind::Color(color) => KnobValue::Color(color.default),
            KnobKind::Vector(vector) => vector.default.clone(),
            KnobKind::Curve(curve) => KnobValue::Curve(curve.default.clone()),
            KnobKind::Gradient(gradient) => KnobValue::Gradient(gradient.default.clone()),
            KnobKind::Grid(grid) => KnobValue::Grid(grid.at_rest.clone()),
            KnobKind::Wheel(_) => KnobValue::Vector3(WheelKnob::AT_REST),
            KnobKind::Tones(tones) => KnobValue::Vector2(tones.default),
            KnobKind::Range(range) => KnobValue::Vector4(range.at_rest()),
            KnobKind::Warper(warper) => KnobValue::Grid(warper.at_rest.clone()),
            KnobKind::Form(form) => KnobValue::Form(form.default()),
        }
    }

    /// Ближайшее значение, которое ручка принимает. `None` — оно другого вида или не число.
    pub fn accepted(&self, value: &KnobValue) -> Option<KnobValue> {
        if !value.is_finite() {
            return None;
        }
        match (&self.kind, value) {
            (KnobKind::Number(knob), KnobValue::Number(number)) => {
                Some(KnobValue::Number(knob.accepted(*number)))
            }
            (KnobKind::Flag { .. }, KnobValue::Flag(_)) => Some(value.clone()),
            (KnobKind::Choice(choice), KnobValue::Choice(id)) => {
                choice.option(*id).map(|_| value.clone())
            }
            (KnobKind::Color(knob), KnobValue::Color(color)) => {
                Some(KnobValue::Color(knob.opacity.accepted(*color)))
            }
            (KnobKind::Vector(knob), _)
                if std::mem::discriminant(&knob.default) == std::mem::discriminant(value) =>
            {
                Some(value.clone().map(|part| knob.limits.clamp(part)))
            }
            (KnobKind::Curve(knob), KnobValue::Curve(curve))
                if curve.ends() == knob.axis.ends() =>
            {
                let fitting = curve.clone().with_heights(|y| knob.limits.clamp(y));
                Some(KnobValue::Curve(fitting))
            }
            (KnobKind::Gradient(knob), KnobValue::Gradient(gradient)) => {
                let fitting = gradient.clone();
                let fitting = fitting.with_colors(|color| knob.opacity.accepted(color));
                Some(KnobValue::Gradient(fitting))
            }
            // Сетка другого размера осталась от другой версии эффекта.
            (KnobKind::Grid(knob), KnobValue::Grid(grid)) if grid.size() == knob.size() => {
                let fitting = grid.clone().with_shifts(|part| knob.limits.clamp(part));
                Some(KnobValue::Grid(fitting))
            }
            (KnobKind::Wheel(knob), KnobValue::Vector3(wheel)) => {
                Some(KnobValue::Vector3(knob.accepted(*wheel)))
            }
            (KnobKind::Tones(knob), KnobValue::Vector2(borders)) => {
                Some(KnobValue::Vector2(knob.accepted(*borders)))
            }
            (KnobKind::Range(knob), KnobValue::Vector4(range)) => {
                Some(KnobValue::Vector4(knob.accepted(*range)))
            }
            (KnobKind::Warper(knob), KnobValue::Grid(grid)) if grid.size() == knob.size() => {
                let fitting = grid.clone();
                let fitting = fitting.with_shifts(|part| WarperKnob::SHIFTS.clamp(part));
                Some(KnobValue::Grid(fitting))
            }
            (KnobKind::Form(knob), KnobValue::Form(form)) => {
                knob.takes(form).then(|| value.clone())
            }
            _ => None,
        }
    }
}

/// Условие показа: ручка `knob` стоит на одном из `values`.
#[derive(Debug, Clone, PartialEq)]
pub struct Visibility {
    pub knob: Id,
    pub values: Vec<KnobValue>,
}

/// Выполнены ли все условия: ручки из них сами видны и стоят на одном из нужных значений. Условие
/// ссылается только на ручку того же списка, стоящую выше, поэтому круга не бывает.
pub fn holds(
    knobs: &[Knob],
    conditions: &[Visibility],
    value_of: &impl Fn(&Knob) -> KnobValue,
) -> bool {
    conditions.iter().all(|condition| {
        let mut all = knobs.iter();
        all.find(|knob| knob.id == condition.knob)
            .is_some_and(|master| {
                condition.values.contains(&value_of(master))
                    && holds(knobs, &master.shown_when, value_of)
            })
    })
}

/// Как значение идёт от ключа к ключу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Smooth,
    /// Держится до следующего ключа и меняется скачком.
    Step,
    /// Ключей у ручки нет.
    Never,
}

#[derive(Debug, Clone, PartialEq)]
pub enum KnobKind {
    Number(NumberKnob),
    Flag {
        default: bool,
    },
    Choice(Choice),
    Color(ColorKnob),
    Vector(VectorKnob),
    Curve(CurveKnob),
    Gradient(GradientKnob),
    Grid(GridKnob),
    Wheel(WheelKnob),
    Tones(TonesKnob),
    Range(RangeKnob),
    Warper(WarperKnob),
    /// Вид фигуры или её путь. В шейдер не идёт: форму строит рендер.
    Form(FormKnob),
}

/// Отрезок допустимых чисел.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub least: f32,
    pub most: f32,
}

impl Span {
    /// `None` — не числа или отрезок пуст.
    pub fn new(least: f32, most: f32) -> Option<Self> {
        (least.is_finite() && most.is_finite() && least < most).then_some(Self { least, most })
    }

    pub const fn clamp(self, number: f32) -> f32 {
        number.clamp(self.least, self.most)
    }

    pub fn contains(self, number: f32) -> bool {
        (self.least..=self.most).contains(&number)
    }

    pub fn covers(self, other: Self) -> bool {
        self.contains(other.least) && self.contains(other.most)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    Fractional,
    Whole,
    /// Зерно случайности: целое, но между соседними числами ничего общего нет, и вместо
    /// ползунка у него кнопка «другой вариант».
    Seed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberKnob {
    pub(crate) precision: Precision,
    pub(crate) default: f32,
    pub(crate) slider: Span,
    pub(crate) limits: Span,
    pub(crate) step: f32,
    pub(crate) unit: Unit,
    pub(crate) course: Course,
    /// Цвета концов ползунка, если по ним понятнее, куда его вести.
    pub(crate) colors: Option<[[f32; 4]; 2]>,
}

/// Как число ведёт себя, пока идёт переход.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Course {
    #[default]
    Steady,
    /// От нуля нарастает к середине перехода и возвращается к нулю: на краях перехода видна
    /// нетронутая картинка.
    Peak,
}

impl Course {
    /// Доля значения на доле пути `progress`.
    pub fn share(self, progress: f32) -> f32 {
        match self {
            Self::Steady => 1.0,
            Self::Peak => (std::f32::consts::PI * progress).sin().max(0.0),
        }
    }
}

impl NumberKnob {
    pub const fn precision(&self) -> Precision {
        self.precision
    }

    /// Удобный размах ползунка.
    pub const fn slider(&self) -> Span {
        self.slider
    }

    /// Предел числа, введённого руками. Шире ползунка или равен ему.
    pub const fn limits(&self) -> Span {
        self.limits
    }

    pub const fn step(&self) -> f32 {
        self.step
    }

    pub const fn unit(&self) -> Unit {
        self.unit
    }

    pub const fn course(&self) -> Course {
        self.course
    }

    /// Цвета левого и правого конца ползунка.
    pub const fn colors(&self) -> Option<[[f32; 4]; 2]> {
        self.colors
    }

    /// Сколько знаков после точки нужно, чтобы был виден один шаг.
    pub fn decimals(&self) -> u8 {
        const MOST: u8 = 4;
        let is_visible = |digits: &u8| {
            let scaled = self.step * 10.0_f32.powi(i32::from(*digits));
            (scaled - scaled.round()).abs() < 1e-3 && scaled >= 0.999
        };
        (0..MOST).find(is_visible).unwrap_or(MOST)
    }

    /// Заводское значение.
    pub const fn default(&self) -> f32 {
        self.default
    }

    /// Ближайшее число, которое ручка принимает.
    pub fn accepted(&self, number: f32) -> f32 {
        let number = match self.precision {
            Precision::Fractional => number,
            // Пределы целой ручки сами целые, поэтому округлённое за них не выйдет.
            Precision::Whole | Precision::Seed => number.round(),
        };
        self.limits.clamp(number)
    }
}

/// Единица числа: подпись в интерфейсе и смысл для рендера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Plain,
    /// Шейдер получает долю: 50 % — это 0,5.
    Percent,
    /// Пиксели кадра проекта: в уменьшенном просмотре эффект выглядит так же.
    Pixels,
    Degrees,
    Seconds,
    Decibels,
    Hertz,
    /// Степень сжатия «N к одному».
    Ratio,
}

impl Unit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Percent => "%",
            Self::Pixels => "px",
            Self::Degrees => "°",
            Self::Seconds => " s",
            Self::Decibels => " dB",
            Self::Hertz => " Hz",
            Self::Ratio => ":1",
        }
    }
}

/// Список вариантов.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub(crate) options: Vec<ChoiceOption>,
    pub(crate) default: Id,
}

impl Choice {
    /// `None` — вариантов нет или обычного среди них нет.
    pub fn new(options: Vec<ChoiceOption>, default: Id) -> Option<Self> {
        let is_listed = options.iter().any(|option| option.id == default);
        is_listed.then_some(Self { options, default })
    }

    pub fn options(&self) -> &[ChoiceOption] {
        &self.options
    }

    pub fn option(&self, id: Id) -> Option<&ChoiceOption> {
        self.options.iter().find(|option| option.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorKnob {
    pub(crate) default: [f32; 4],
    pub(crate) opacity: Opacity,
    pub(crate) space: ColorSpace,
}

impl ColorKnob {
    pub const fn opacity(&self) -> Opacity {
        self.opacity
    }

    /// В каком виде цвет ждёт шейдер. Хранится он всегда таким, каким виден на экране.
    pub const fn space(&self) -> ColorSpace {
        self.space
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opacity {
    Solid,
    Adjustable,
}

impl Opacity {
    /// Ближайший цвет, который ручка принимает.
    fn accepted(self, color: [f32; 4]) -> [f32; 4] {
        let [red, green, blue, alpha] = color.map(|part| part.max(0.0));
        let alpha = match self {
            Self::Adjustable => alpha.min(1.0),
            Self::Solid => 1.0,
        };
        [red, green, blue, alpha]
    }
}

/// Виды цвета те же, что у картинки в шейдере: `docs/color.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    Light,
    Grade,
    Screen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorKnob {
    pub(crate) default: KnobValue,
    pub(crate) role: VectorRole,
    pub(crate) limits: Span,
    pub(crate) unit: Unit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradientKnob {
    pub(crate) default: Gradient,
    pub(crate) opacity: Opacity,
    pub(crate) space: ColorSpace,
}

impl GradientKnob {
    pub const fn opacity(&self) -> Opacity {
        self.opacity
    }

    /// В каком виде цвета ждёт шейдер: в нём же они и смешиваются.
    pub const fn space(&self) -> ColorSpace {
        self.space
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridKnob {
    pub(crate) at_rest: Grid,
    pub(crate) limits: Span,
}

impl GridKnob {
    /// Столбцы и строки узлов.
    pub fn size(&self) -> [usize; 2] {
        self.at_rest.size()
    }

    /// Предел сдвига узла по каждой оси.
    pub const fn limits(&self) -> Span {
        self.limits
    }
}

impl VectorKnob {
    pub const fn role(&self) -> VectorRole {
        self.role
    }

    /// Предел каждого числа.
    pub const fn limits(&self) -> Span {
        self.limits
    }

    pub const fn unit(&self) -> Unit {
        self.unit
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorRole {
    /// Место на картинке в долях её сторон: его тянут прямо в кадре.
    Point,
    /// Просто числа: направление, размер, набор множителей.
    Plain,
}
