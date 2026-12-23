//! Эффект и его ручки: что они значат, в каких пределах ходят и когда видны.
use crate::{
    CurveKnob, EffectFiles, Fingerprint, Gradient, Grid, Id, KnobScope, KnobValue, Pass, RangeKnob,
    Tile, TonesKnob, WarperKnob, WheelKnob,
};

/// Имя ручки, которая есть у каждого эффекта картинки.
pub(crate) const MIX: &str = "mix";

/// Имя ручки, которая есть у каждого перехода: по этой кривой он идёт от начала к концу.
pub(crate) const PACE: &str = "pace";

/// Поле структуры `Params`, в которое попадает ручка: в WGSL нет имён с дефисом.
pub(crate) fn field_of(id: Id) -> String {
    id.as_str().replace('-', "_")
}

/// Эффект: описание, ручки и проходы.
#[derive(Debug, Clone)]
pub struct Effect {
    pub(crate) id: Id,
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) category: String,
    pub(crate) role: Role,
    pub(crate) target: EffectTarget,
    pub(crate) tags: Vec<String>,
    pub(crate) version: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) license: Option<String>,
    pub(crate) knobs: Vec<Knob>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) tile: Tile,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) files: EffectFiles,
}

impl PartialEq for Effect {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

impl Effect {
    pub const fn id(&self) -> Id {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Что эффект делает, одной-двумя фразами.
    pub fn about(&self) -> &str {
        &self.about
    }

    pub fn category(&self) -> &str {
        &self.category
    }

    pub const fn role(&self) -> Role {
        self.role
    }

    pub const fn target(&self) -> EffectTarget {
        self.target
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Номер для людей. Одинаковые ли это эффекты, по нему судить нельзя.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    pub fn license(&self) -> Option<&str> {
        self.license.as_deref()
    }

    /// Ручки в порядке показа.
    pub fn knobs(&self) -> &[Knob] {
        &self.knobs
    }

    pub fn knob(&self, id: Id) -> Option<&Knob> {
        self.knobs.iter().find(|knob| knob.id == id)
    }

    /// Ручка, которую шейдер получает в поле `field` своей структуры `Params`.
    pub fn knob_of_field(&self, field: &str) -> Option<&Knob> {
        // Общие ручки применяет рендер: примени их ещё и шейдер, эффект ослаб бы дважды.
        let is_own = |knob: &&Knob| !matches!(knob.id.as_str(), MIX | PACE);
        let mut knobs = self.knobs.iter().filter(is_own);
        knobs.find(|knob| knob.field() == field)
    }

    /// Проходы по порядку. У эффектов звука и у таблицы цвета их нет.
    pub fn passes(&self) -> &[Pass] {
        &self.passes
    }

    pub const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// Файлы, из которых эффект прочитан.
    pub const fn files(&self) -> &EffectFiles {
        &self.files
    }

    /// Нужна ли сейчас ручка: видна сама и видно то, от чего она зависит. Значение скрытой ручки
    /// при этом никуда не девается.
    pub fn is_shown(&self, knob: &Knob, value_of: &impl Fn(&Knob) -> KnobValue) -> bool {
        self.holds(&knob.shown_when, value_of)
    }

    pub(crate) fn holds(
        &self,
        conditions: &[Visibility],
        value_of: &impl Fn(&Knob) -> KnobValue,
    ) -> bool {
        conditions.iter().all(|condition| {
            // Описание проверено: ручка из условия есть и стоит выше, поэтому круга не бывает.
            self.knob(condition.knob).is_some_and(|master| {
                condition.values.contains(&value_of(master)) && self.is_shown(master, value_of)
            })
        })
    }
}

/// Куда эффект ставят.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// На клип, слой или дорожку.
    Clip,
    /// На склейку двух клипов: это переход. Он получает обе картинки и долю пройденного пути.
    Cut,
}

/// На что действует эффект: от этого зависит, какому клипу его можно назначить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectTarget {
    Picture,
    Sound,
}

/// Одна ручка эффекта.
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
    Flag { default: bool },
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
    pub(crate) fn share(self, progress: f32) -> f32 {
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

    fn accepted(&self, number: f32) -> f32 {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorRole {
    /// Место на картинке в долях её сторон: его тянут прямо в кадре.
    Point,
    /// Просто числа: направление, размер, набор множителей.
    Plain,
}
