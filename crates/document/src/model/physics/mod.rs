//! Физика клипа: падает ли он, держит ли других или сам их толкает.
//!
//! Документ хранит только ручки. Где лежит каждая буква, знает расчёт ([`path`]): он идёт отдельно, а клип спрашивает
//! у него своё место, как спрашивает у предмета на видео.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `limp_line` | Ход верёвки и витки пружины |
//! | `path` | Куда физика увела тело: вопрос клипа к расчёту |
//! | `role` | Кем клип бывает: телом, верёвкой, шарниром, силой |
mod limp_line;
mod path;
mod role;

pub use limp_line::{LimpCourse, coiled};
pub use path::{Basis, Bodies, Broken, Readiness, Recount, Ride, Rings, Strike};
pub use role::{ForceKind, JointKind, LinkKind, MatterKind, PhysicsRole, RoleGround};

use super::{
    ids::{ClipId, MediaId},
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit},
    mask::MaskVector,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick, pick_each};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue, description, holds};
use std::sync::LazyLock;

/// Кадр обычного размера: заводские длины заданы для него.
const USUAL: f32 = 1.0;

/// Описания в том же порядке, что в `knobs.toml`.
#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("knobs.toml"))
        .unwrap_or_else(|error| panic!("описание физики не читается: {error}"))
});

/// Чем управляет ручка физики. Порядок тот же, что в `knobs.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsKnob {
    Acts,
    Strength,
    Direction,
    Reach,
    Gusts,
    ComesFrom,
    Flow,
    /// То же у дыма и огня: у них открыт или закрыт любой источник, а не только струя.
    GasFlow,
    FillLevel,
    FillTime,
    Thickness,
    Splash,
    Rise,
    FlameHeight,
    Swirls,
    Fumes,
    /// Сбивает ли огонь то, что на него льётся, и когда он загорается снова.
    Quenched,
    Relights,
    Lasts,
    Slope,
    Tint,
    JetWidth,
    JetSpeed,
    Aim,
    BoxSides,
    GoesOn,
    WarmUp,
    Shine,
    Foam,
    Mottled,
    GrainSize,
    FumeTint,
    Veil,
    Glow,
    Relief,
    Density,
    Detail,
    WhileEditing,
    Pattern,
    Pieces,
    HeldBy,
    LooksLike,
    Toughness,
    Shards,
    BreaksOff,
    Burst,
    CrackEdges,
    Variant,
    Weight,
    Bounce,
    Grip,
    Firmness,
    Pace,
    Wobble,
    Puff,
    Stiffness,
    Shading,
    Coils,
    CoilWidth,
    Speed,
    Power,
    StartHeld,
    FinishHeld,
    Strands,
    Spread,
    Breaks,
    BreaksAt,
    Stays,
    Starts,
    StartTime,
    KeepsPush,
    Edges,
    Turns,
    Air,
    Throw,
    Spin,
    Meets,
    HitVolume,
    HitLeast,
}

impl PhysicsKnob {
    const ALL: [Self; 79] = [
        Self::Acts,
        Self::Strength,
        Self::Direction,
        Self::Reach,
        Self::Gusts,
        Self::ComesFrom,
        Self::Flow,
        Self::GasFlow,
        Self::FillLevel,
        Self::FillTime,
        Self::Thickness,
        Self::Splash,
        Self::Rise,
        Self::FlameHeight,
        Self::Swirls,
        Self::Fumes,
        Self::Quenched,
        Self::Relights,
        Self::Lasts,
        Self::Slope,
        Self::Tint,
        Self::JetWidth,
        Self::JetSpeed,
        Self::Aim,
        Self::BoxSides,
        Self::GoesOn,
        Self::WarmUp,
        Self::Shine,
        Self::Foam,
        Self::Mottled,
        Self::GrainSize,
        Self::FumeTint,
        Self::Veil,
        Self::Glow,
        Self::Relief,
        Self::Density,
        Self::Detail,
        Self::WhileEditing,
        Self::Pattern,
        Self::Pieces,
        Self::HeldBy,
        Self::LooksLike,
        Self::Toughness,
        Self::Shards,
        Self::BreaksOff,
        Self::Burst,
        Self::CrackEdges,
        Self::Variant,
        Self::Weight,
        Self::Bounce,
        Self::Grip,
        Self::Firmness,
        Self::Pace,
        Self::Wobble,
        Self::Puff,
        Self::Stiffness,
        Self::Shading,
        Self::Coils,
        Self::CoilWidth,
        Self::Speed,
        Self::Power,
        Self::StartHeld,
        Self::FinishHeld,
        Self::Strands,
        Self::Spread,
        Self::Breaks,
        Self::BreaksAt,
        Self::Stays,
        Self::Starts,
        Self::StartTime,
        Self::KeepsPush,
        Self::Edges,
        Self::Turns,
        Self::Air,
        Self::Throw,
        Self::Spin,
        Self::Meets,
        Self::HitVolume,
        Self::HitLeast,
    ];

    /// Ручки, у которых каждое вещество начинает со своего значения.
    const OF_MATTER: [Self; 7] = [
        Self::Tint,
        Self::Aim,
        Self::JetWidth,
        Self::JetSpeed,
        Self::BoxSides,
        Self::Detail,
        Self::Edges,
    ];

    /// Размеры источника вещества: они заданы для кадра обычной высоты.
    const SOURCE_LENGTHS: [Self; 3] = [Self::JetWidth, Self::JetSpeed, Self::BoxSides];

    pub fn knob(self) -> &'static Knob {
        &KNOBS[self as usize]
    }

    pub fn id(self) -> Id {
        self.knob().id()
    }

    /// Все ручки, видны они сейчас или нет.
    pub fn all() -> &'static [Knob] {
        &KNOBS
    }

    /// Чья это ручка по её имени.
    pub fn of(id: Id) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.id() == id)
    }

    pub fn described(id: Id) -> Option<&'static Knob> {
        KNOBS.iter().find(|knob| knob.id() == id)
    }

    /// Название для списка ключей: там не видно, чья это ручка.
    pub fn label(id: Id) -> Option<String> {
        Some(format!("Physics: {}", Self::described(id)?.name()))
    }
}

#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
fn choice(name: &str) -> KnobValue {
    let id = Id::new(name).unwrap_or_else(|| panic!("негодное имя {name}"));
    KnobValue::Choice(id)
}

/// На какие тела распадается титр.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pieces {
    Whole,
    Words,
    Letters,
}

impl Pieces {
    pub fn value(self) -> KnobValue {
        choice(match self {
            Self::Whole => "whole",
            Self::Words => "words",
            Self::Letters => "letters",
        })
    }
}

/// Когда тело отпускают.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Start {
    /// Когда закончится его появление.
    AfterIn,
    /// Через столько времени от начала клипа.
    At(Time),
    WhenHit,
}

/// Какие края кадра держат тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldingEdges {
    Bottom,
    All,
    None,
}

/// За что приколота ткань.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldBy {
    Left,
    LeftCorners,
    Top,
    TopCorners,
    Right,
    Nothing,
}

/// Как трескается то, что бьётся.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LooksLike {
    Glass,
    Stone,
    Wood,
}

/// Откуда берётся вещество.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComesFrom {
    Stream,
    /// Прямоугольник, полный с самого начала.
    Box,
    /// Внутренность названного предмета, полная с самого начала.
    Object,
    /// То же, но прибывает понемногу, а предмет держит вещество в себе, как стакан.
    Fills,
}

impl ComesFrom {
    /// Источник по имени варианта в `knobs.toml`.
    pub fn named(id: &str) -> Self {
        match id {
            "box" => Self::Box,
            "object" => Self::Object,
            "fills" => Self::Fills,
            _ => Self::Stream,
        }
    }

    /// Нужен ли источнику чужой предмет.
    pub const fn needs_object(self) -> bool {
        matches!(self, Self::Object | Self::Fills)
    }
}

/// С кем тело сталкивается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingRule {
    Everything,
    Only,
    Except,
}

impl MeetingRule {
    pub fn value(self) -> KnobValue {
        choice(match self {
            Self::Everything => "everything",
            Self::Only => "only",
            Self::Except => "except",
        })
    }
}

/// За что держится конец верёвки или шарнир: клип со всеми его кусками и точка на нём.
#[derive(Debug, Clone, PartialEq)]
pub struct Grip {
    pub pieces: Vec<ClipId>,
    /// Точка нетронутого клипа, от его середины.
    pub spot: MaskVector,
}

essence::essence! {
    struct Grip { pieces, spot }
}

/// Физика клипа вместе с ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Physics {
    values: KnobValues,
    keyframes: KnobKeyframes,
    /// Кого назвали в «Collides with»; разрезанный клип — всеми кусками.
    named: Vec<ClipId>,
    /// За кого держатся начало и конец линии, а у шарнира — кого он скрепляет. `None` — за саму картинку.
    grips: [Option<Grip>; 2],
    /// Что звучит при ударе.
    sound: Option<MediaId>,
    /// Падение превращено в ключи: с этого момента от начала клипа его ведут они. Сам клип больше не падает, но другим
    /// по-прежнему мешает.
    on_keys: Option<Time>,
}

essence::essence! {
    struct Physics { values, keyframes, named, grips, sound, on_keys }
}

impl Inherit for Physics {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            named: pick(&self.named, &then.named, &now.named),
            grips: pick(&self.grips, &then.grips, &now.grips),
            sound: pick(&self.sound, &then.sound, &now.sound),
            on_keys: pick(&self.on_keys, &then.on_keys, &now.on_keys),
        }
    }
}

/// Саму физику вид добавляет или убирает целиком, а ручки меняет по одной.
impl Inherit for Option<Physics> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match (self, then, now) {
            (Some(own), Some(then), Some(now)) => Some(own.inherited(then, now, way)),
            _ => pick(self, then, now),
        }
    }
}

impl PhysicsRole {
    /// Ручки, у которых эта роль с завода начинает не так, как остальные.
    pub const fn own_starts(self) -> &'static [PhysicsKnob] {
        match self {
            Self::Matter(_) => &PhysicsKnob::OF_MATTER,
            Self::Force(_) => &[PhysicsKnob::Direction],
            _ => &[],
        }
    }
}

impl Physics {
    pub fn new(role: PhysicsRole) -> Self {
        let mut fresh = Self::default();
        match role {
            PhysicsRole::Force(force) => fresh.become_force(force),
            PhysicsRole::Matter(matter) => fresh.become_matter(matter, USUAL),
            _ => fresh.set_constant(PhysicsKnob::Acts.id(), &role.value()),
        }
        fresh
    }

    /// Становится другой силой. Направление, которого человек не трогал, меняется вместе с видом: ветер чаще дует
    /// сбоку, а тяжесть тянет вниз.
    pub(crate) fn become_force(&mut self, force: ForceKind) {
        self.become_role(PhysicsRole::Force(force), USUAL);
    }

    /// Становится другим веществом. `ratio` — во сколько раз кадр больше обычного. Цвет, которого человек не трогал, меняется вместе с видом: песок редко бывает синим.
    pub(crate) fn become_matter(&mut self, matter: MatterKind, ratio: f32) {
        self.become_role(PhysicsRole::Matter(matter), ratio);
        // Дым внутри предмета не удержать: он идёт от его краёв.
        if matter.is_gas() && self.comes_from() == ComesFrom::Fills {
            self.set_constant(PhysicsKnob::ComesFrom.id(), &choice("object"));
        }
    }

    /// Меняет роль, а вместе с ней те из её собственных ручек, которые стояли, как у прежней роли с завода.
    fn become_role(&mut self, role: PhysicsRole, ratio: f32) {
        let is_untouched = |knob: &&PhysicsKnob| {
            self.constant(knob.id()) == Some(self.factory(knob.knob(), ratio))
        };
        let own = role.own_starts().iter();
        let untouched: Vec<PhysicsKnob> = own.filter(is_untouched).copied().collect();
        self.set_constant(PhysicsKnob::Acts.id(), &role.value());
        for knob in untouched {
            self.set_constant(knob.id(), &self.factory(knob.knob(), ratio));
        }
    }

    /// Заводское значение ручки у этой роли в кадре, который в `ratio` раз больше обычного: песок жёлтый, а не синий, ветер дует вбок, а не вниз, дым
    /// идёт вверх. Источник вещества в маленьком кадре меньше.
    pub fn factory(&self, knob: &Knob, ratio: f32) -> KnobValue {
        let own = PhysicsKnob::of(knob.id());
        let special = match (self.matter(), self.force()) {
            (Some(matter), _) => own.and_then(|own| matter.usual(own)),
            (_, Some(ForceKind::Wind)) if own == Some(PhysicsKnob::Direction) => {
                Some(KnobValue::Number(0.0))
            }
            _ => None,
        };
        let usual = special.unwrap_or_else(|| knob.default());
        let is_long = self.matter().is_some()
            && own.is_some_and(|own| PhysicsKnob::SOURCE_LENGTHS.contains(&own));
        if !is_long {
            return usual;
        }
        usual.map(|side| (side * ratio).round())
    }

    /// Физика из файла. Чужие и негодные значения не остаются.
    pub fn restored(saved: &KnobValues, mut keyframes: KnobKeyframes, named: Vec<ClipId>) -> Self {
        let mut fresh = Self {
            named,
            ..Self::default()
        };
        for (key, value) in saved {
            fresh.set_constant(*key, value);
        }
        keyframes.retain(|key| PhysicsKnob::described(key).is_some());
        fresh.keyframes = keyframes;
        fresh
    }

    pub fn role(&self) -> PhysicsRole {
        self.chosen(PhysicsKnob::Acts)
            .map_or(PhysicsRole::Solid, |id| PhysicsRole::named(id.as_str()))
    }

    pub fn is_solid(&self) -> bool {
        self.role() == PhysicsRole::Solid
    }

    /// `None` — клип не сила.
    pub fn force(&self) -> Option<ForceKind> {
        match self.role() {
            PhysicsRole::Force(force) => Some(force),
            _ => None,
        }
    }

    /// `None` — клип не вещество.
    pub fn matter(&self) -> Option<MatterKind> {
        match self.role() {
            PhysicsRole::Matter(matter) => Some(matter),
            _ => None,
        }
    }

    pub fn comes_from(&self) -> ComesFrom {
        let chosen = self.chosen(PhysicsKnob::ComesFrom);
        chosen.map_or(ComesFrom::Stream, |id| ComesFrom::named(id.as_str()))
    }

    /// Считают ли вещество грубее, пока монтаж правят.
    pub fn is_draft_while_editing(&self) -> bool {
        let chosen = self.chosen(PhysicsKnob::WhileEditing);
        chosen.is_some_and(|id| id.as_str() == "draft")
    }

    /// Кончается ли источник дыма сразу: вся форма разом становится дымом.
    pub fn gives_once(&self) -> bool {
        let is_whole = matches!(self.comes_from(), ComesFrom::Box | ComesFrom::Object);
        let chosen = self.chosen(PhysicsKnob::GoesOn);
        is_whole && chosen.is_some_and(|id| id.as_str() == "once")
    }

    /// Цвет вещества: красный, зелёный, синий и непрозрачность, как их видно на экране.
    pub fn tint_at(&self, at: Time) -> [f32; 4] {
        self.color_at(PhysicsKnob::Tint, at)
    }

    /// То же у любой цветной ручки.
    pub fn color_at(&self, knob: PhysicsKnob, at: Time) -> [f32; 4] {
        match self.settled(knob, at) {
            KnobValue::Color(color) => color,
            _ => [1.0; 4],
        }
    }

    pub fn looks_like(&self) -> LooksLike {
        let chosen = self.chosen(PhysicsKnob::LooksLike);
        match chosen.as_ref().map(|id| id.as_str()) {
            Some("stone") => LooksLike::Stone,
            Some("wood") => LooksLike::Wood,
            _ => LooksLike::Glass,
        }
    }

    pub fn pieces(&self) -> Pieces {
        match self
            .chosen(PhysicsKnob::Pieces)
            .as_ref()
            .map(|id| id.as_str())
        {
            Some("whole") => Pieces::Whole,
            Some("words") => Pieces::Words,
            _ => Pieces::Letters,
        }
    }

    pub fn start(&self) -> Start {
        match self
            .chosen(PhysicsKnob::Starts)
            .as_ref()
            .map(|id| id.as_str())
        {
            Some("at_time") => {
                let seconds = f64::from(self.number_at(PhysicsKnob::StartTime, Time::ZERO));
                Start::At(Time::try_from_secs_f64(seconds).unwrap_or(Time::ZERO))
            }
            Some("when_hit") => Start::WhenHit,
            _ => Start::AfterIn,
        }
    }

    pub fn edges(&self) -> HoldingEdges {
        match self
            .chosen(PhysicsKnob::Edges)
            .as_ref()
            .map(|id| id.as_str())
        {
            Some("all") => HoldingEdges::All,
            Some("none") => HoldingEdges::None,
            _ => HoldingEdges::Bottom,
        }
    }

    pub fn held_by(&self) -> HeldBy {
        match self
            .chosen(PhysicsKnob::HeldBy)
            .as_ref()
            .map(|id| id.as_str())
        {
            Some("left_corners") => HeldBy::LeftCorners,
            Some("top") => HeldBy::Top,
            Some("top_corners") => HeldBy::TopCorners,
            Some("right") => HeldBy::Right,
            Some("nothing") => HeldBy::Nothing,
            _ => HeldBy::Left,
        }
    }

    pub fn meeting_rule(&self) -> MeetingRule {
        match self
            .chosen(PhysicsKnob::Meets)
            .as_ref()
            .map(|id| id.as_str())
        {
            Some("only") => MeetingRule::Only,
            Some("except") => MeetingRule::Except,
            _ => MeetingRule::Everything,
        }
    }

    /// Кого назвали в «Collides with».
    pub fn named(&self) -> &[ClipId] {
        &self.named
    }

    /// С какого момента падение лежит на ключах. `None` — его считает физика.
    pub const fn on_keys(&self) -> Option<Time> {
        self.on_keys
    }

    pub const fn set_on_keys(&mut self, from: Option<Time>) {
        self.on_keys = from;
    }

    pub const fn sound(&self) -> Option<MediaId> {
        self.sound
    }

    pub const fn set_sound(&mut self, sound: Option<MediaId>) {
        self.sound = sound;
    }

    pub(crate) const fn named_mut(&mut self) -> &mut Vec<ClipId> {
        &mut self.named
    }

    pub const fn grips(&self) -> &[Option<Grip>; 2] {
        &self.grips
    }

    pub fn set_grip(&mut self, end: usize, grip: Option<Grip>) {
        if let Some(own) = self.grips.get_mut(end) {
            *own = grip;
        }
    }

    /// Смотрит ли физика на другие клипы.
    pub fn leans_on_others(&self) -> bool {
        !self.named.is_empty() || self.grips.iter().any(Option::is_some)
    }

    /// Меняет ссылки на другие клипы. Зацепка, которой держаться больше не за что, пропадает.
    pub(crate) fn change_clips(&mut self, change: impl Fn(&mut Vec<ClipId>)) {
        change(&mut self.named);
        for own in &mut self.grips {
            if let Some(grip) = own {
                change(&mut grip.pieces);
                if grip.pieces.is_empty() {
                    *own = None;
                }
            }
        }
    }

    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub fn constant(&self, key: Id) -> Option<KnobValue> {
        let knob = PhysicsKnob::described(key)?;
        let own = self.values.get(&key).cloned();
        Some(own.unwrap_or_else(|| knob.default()))
    }

    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let (knob, own) = (PhysicsKnob::described(key)?, self.constant(key)?);
        Some(self.keyframes.settle(key, knob, &own, at))
    }

    fn settled(&self, knob: PhysicsKnob, at: Time) -> KnobValue {
        let value = self.value_at(knob.id(), at);
        value.unwrap_or_else(|| knob.knob().default())
    }

    /// Имя выбранного значения. Такие ручки ключей не держат.
    fn chosen(&self, knob: PhysicsKnob) -> Option<Id> {
        match self.settled(knob, Time::ZERO) {
            KnobValue::Choice(id) => Some(id),
            _ => None,
        }
    }

    pub fn number_at(&self, knob: PhysicsKnob, at: Time) -> f32 {
        self.settled(knob, at).number().unwrap_or_default()
    }

    pub fn vector_at(&self, knob: PhysicsKnob, at: Time) -> MaskVector {
        match self.settled(knob, at).vector() {
            Some(&[x, y]) => MaskVector::new(x, y),
            _ => MaskVector::ZERO,
        }
    }

    pub fn flag(&self, knob: PhysicsKnob) -> bool {
        self.settled(knob, Time::ZERO) == KnobValue::Flag(true)
    }

    /// Ручки, которые сейчас на что-то влияют.
    pub fn shown_knobs(&self, at: Time) -> Vec<&'static Knob> {
        let value_of = |knob: &Knob| {
            let value = self.value_at(knob.id(), at);
            value.unwrap_or_else(|| knob.default())
        };
        let knobs = KNOBS.iter();
        knobs
            .filter(|knob| holds(&KNOBS, knob.shown_when(), &value_of))
            .collect()
    }

    pub fn set_constant(&mut self, key: Id, value: &KnobValue) {
        let Some(knob) = PhysicsKnob::described(key) else {
            return;
        };
        let Some(value) = knob.accepted(value) else {
            return;
        };
        if value == knob.default() {
            self.values.remove(&key);
        } else {
            self.values.insert(key, value);
        }
    }

    /// Правая половина клипа, разрезанного в `cut` от начала: отпускают её в тот же момент монтажа, что и целую.
    pub(crate) fn go_on_from(&mut self, cut: Time) {
        let left = |from: Time| Time::from_ticks((from.ticks() - cut.ticks()).max(0));
        self.on_keys = self.on_keys.map(left);
        if let Start::At(start) = self.start() {
            let left = (start.as_secs_f64() - cut.as_secs_f64()).max(0.0);
            self.set_constant(PhysicsKnob::StartTime.id(), &KnobValue::Number(left as f32));
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = PhysicsKnob::described(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(knob, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        self.keyframes
            .change_knob(key, PhysicsKnob::described(key), edit)
    }

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        for key in moving {
            if let Some(value) = self.value_at(key, at) {
                self.set_constant(key, &value);
            }
        }
        self.keyframes = KnobKeyframes::default();
    }
}

weighs!(Physics {
    heap: [values, keyframes, grips],
    lists: [named],
    plain: [sound, on_keys],
    shared: [],
});

weighs!(Grip {
    heap: [],
    lists: [pieces],
    plain: [spot],
    shared: [],
});

#[cfg(test)]
mod tests;
