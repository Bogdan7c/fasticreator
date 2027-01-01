//! Творческие данные проекта: эффекты и переходы клипов. Титры — в [`crate::model::text`].
//!
//! Сами эффекты и переходы описаны в крейте `effect-catalog`; здесь — то, что хранит документ:
//! какой эффект назначен клипу или склейке, с какими значениями и в каком порядке.

mod ripples;
mod shared;
mod stack;
pub use ripples::{DropsFall, RippleKnob, Ripples};
pub use shared::{ShareScope, SharedEffect};

weighs!(EffectInstance {
    heap: [kind, keyframes, masks, name],
    lists: [],
    plain: [id, enabled, head_start, folder, shared],
    shared: [],
});
weighs!(Transition {
    heap: [kind],
    lists: [],
    plain: [id, joint, duration],
    shared: [],
});
weighs!(UnknownEffect {
    heap: [provider_id, kind_id, values],
    lists: [],
    plain: [],
    // Тексты эффекта, которого в программе нет: они приходят с проектом и правками не множатся.
    shared: [copy],
});

/// Описание эффекта у всех его экземпляров одно, а значения ручек свои.
impl crate::model::weight::Weight for EffectKind {
    fn heap(&self) -> usize {
        match self {
            Self::Catalog(settings) => settings.values().heap(),
            Self::Lut(lut) => lut.settings().values().heap(),
            Self::Unknown(unknown) => unknown.heap(),
        }
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        if let Self::Lut(lut) = self {
            let table = &**lut.table();
            let stages = table.curve().into_iter().chain(table.cube());
            let numbers = stages.map(|stage| size_of_val(stage.colors()));
            found.push(SharedPart::new(table, numbers.sum()));
        }
    }
}

#[cfg(test)]
mod stack_tests;
pub(crate) use stack::StackEnd;
pub use stack::{
    EffectFolder, EffectPlacement, EffectStack, FolderContent, FolderEdit, FolderOrder,
    MissingPlace, StackPart,
};

use crate::model::difference::{Compare, Detail, DocumentObject, Property, compares};
use crate::model::effect_name::EffectName;
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::{ClipId, EffectId, FolderId, TransitionId};
use crate::model::inherit::{Inherit, Way, inherits, pick, pick_each};
use crate::model::keyframe::{KeyframeError, KnobKeyframes, TrackEdit, changes_smoothly};
use crate::model::lut::LutSettings;
use crate::model::mask::MaskStack;
use crate::model::time::Time;
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::{SharedPart, weighs};
use effect_catalog::{Effect, EffectFiles, KnobValues, Role, Settings};
use property::{Id, Knob, KnobValue};
use std::sync::Arc;

/// Что именно назначено клипу или склейке: переход — такой же эффект, только картинок у него две.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectKind {
    /// Эффект каталога.
    Catalog(Settings),
    /// Таблица цвета из файла .cube.
    Lut(LutSettings),
    /// Эффект, которого в этой программе нет: хранится со всеми настройками, но не рисуется.
    Unknown(UnknownEffect),
}

essence::essence! {
    enum EffectKind { Catalog(part), Lut(part), Unknown(part) }
}

/// То, что известно об отсутствующем эффекте. Появится он сам — появятся и его ручки.
#[derive(Debug, Clone, PartialEq)]
pub struct UnknownEffect {
    pub provider_id: String,
    pub kind_id: String,
    pub values: KnobValues,
    /// Файлы, которые прочитать не удалось. `None` — проект их не хранит.
    pub copy: Option<Arc<EffectFiles>>,
}

essence::essence! {
    struct UnknownEffect { provider_id, kind_id, values, copy }
}

impl From<&Arc<Effect>> for EffectKind {
    /// Эффект с заводскими значениями.
    fn from(effect: &Arc<Effect>) -> Self {
        Self::Catalog(Settings::new(Arc::clone(effect)))
    }
}

impl From<BuiltInEffect> for EffectKind {
    fn from(effect: BuiltInEffect) -> Self {
        Self::Catalog(effect.settings())
    }
}

impl EffectKind {
    /// Этот ли встроенный эффект, каких бы значений ни были его ручки.
    pub fn is(&self, effect: BuiltInEffect) -> bool {
        let settings = self.settings();
        settings.is_some_and(|settings| settings.effect().id() == effect.description().id())
    }

    /// На что действует эффект; для неизвестного ответа нет.
    pub fn target(&self) -> Option<EffectTarget> {
        self.settings().map(|settings| settings.effect().target())
    }

    /// Куда эффект кладут: на клип или на склейку. Для неизвестного ответа нет.
    pub fn role(&self) -> Option<Role> {
        self.settings().map(|settings| settings.effect().role())
    }

    /// Подпись для пользователя: таблицу цвета называем именем её файла.
    pub fn label(&self) -> &str {
        match self {
            Self::Catalog(settings) => settings.effect().name(),
            Self::Lut(settings) => settings.table().name(),
            Self::Unknown(effect) => &effect.kind_id,
        }
    }

    /// Описание эффекта и положение его ручек. У неизвестного описания нет.
    pub const fn settings(&self) -> Option<&Settings> {
        match self {
            Self::Catalog(settings) => Some(settings),
            Self::Lut(settings) => Some(settings.settings()),
            Self::Unknown(_) => None,
        }
    }

    /// Постоянное имя эффекта. `None` — это таблица цвета или имя негодное.
    pub fn catalog_id(&self) -> Option<Id> {
        match self {
            Self::Catalog(settings) => Some(settings.effect().id()),
            Self::Lut(_) => None,
            Self::Unknown(effect) => Id::new(&effect.kind_id),
        }
    }

    /// Ручки эффекта в порядке показа.
    pub fn knobs(&self) -> &[Knob] {
        self.settings()
            .map_or(&[], |settings| settings.effect().knobs())
    }

    /// Копия с другим постоянным значением ручки. `None` — такой ручки нет или значение не для
    /// неё.
    pub fn with_value(&self, key: Id, value: &KnobValue) -> Option<Self> {
        let changed = self.settings()?.with_value(key, value)?;
        match self {
            Self::Catalog(_) => Some(Self::Catalog(changed)),
            Self::Lut(settings) => Some(Self::Lut(settings.with_settings(changed))),
            Self::Unknown(_) => None,
        }
    }

    /// Копия, в которой ручки стоят как в наборе `values`. Чего в этой версии эффекта нет,
    /// пропускается.
    #[must_use]
    pub fn with_values(&self, values: &KnobValues) -> Self {
        let values = values.iter();
        values.fold(self.clone(), |kind, (key, value)| {
            kind.with_value(*key, value).unwrap_or(kind)
        })
    }

    /// Копия с заводскими значениями ручек.
    #[must_use]
    pub fn with_factory_values(&self) -> Self {
        let knobs = self.knobs().iter();
        self.with_values(&knobs.map(|knob| (knob.id(), knob.default())).collect())
    }

    /// Тот же эффект с кодом `code`. Положение ручек остаётся: то, чего в новой версии нет,
    /// хранится и вернётся вместе с прежней. `None` — у таблицы цвета своего кода нет.
    pub fn with_code(&self, code: &Arc<Effect>) -> Option<Self> {
        let values = match self {
            Self::Catalog(settings) => settings.values().clone(),
            Self::Unknown(effect) => effect.values.clone(),
            Self::Lut(_) => return None,
        };
        let settings = Settings::restored(Arc::clone(code), values);
        Some(Self::Catalog(settings))
    }

    /// Чем станет этот эффект, если вместо него выбрать `effect`. Тот же самый сохраняет ручки,
    /// другой приходит с заводскими.
    pub fn switched_to(&self, effect: &Arc<Effect>) -> Self {
        let is_same = self.catalog_id() == Some(effect.id());
        let kept = is_same.then(|| self.with_code(effect)).flatten();
        kept.unwrap_or_else(|| Self::from(effect))
    }

    /// Ручки, которые при постоянных значениях на что-то влияют, в порядке показа.
    pub fn shown_knobs(&self) -> Vec<&Knob> {
        let value_of = |knob: &Knob| {
            let value = self.settings().and_then(|it| it.value(knob.id()));
            value.cloned().unwrap_or_else(|| knob.default())
        };
        self.shown_knobs_with(&value_of)
    }

    /// То же для значений, которые отвечает `value_of`.
    fn shown_knobs_with(&self, value_of: &impl Fn(&Knob) -> KnobValue) -> Vec<&Knob> {
        let Some(settings) = self.settings() else {
            return Vec::new();
        };
        let effect = settings.effect();
        let knobs = effect.knobs().iter();
        knobs
            .filter(|knob| effect.is_shown(knob, value_of))
            .collect()
    }

    /// Тот же это эффект, пусть и с другими значениями ручек.
    pub fn is_same_effect(&self, other: &Self) -> bool {
        // Ручки таблиц цвета значат одно и то же, какая бы таблица ни стояла.
        match (self.settings(), other.settings()) {
            (Some(one), Some(other)) => one.effect().id() == other.effect().id(),
            _ => false,
        }
    }
}

/// Один эффект клипа. Ключи его ручек живут вместе с ним: переезжают при копировании,
/// вставке и разрезе и исчезают, когда эффект убирают.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectInstance {
    id: EffectId,
    kind: EffectKind,
    enabled: bool,
    /// Ключи ручек по их постоянным именам.
    keyframes: EffectKeyframes,
    /// Где эффект действует; без масок — везде.
    masks: MaskStack,
    /// Сколько эффект уже идёт к началу клипа: растёт, когда у клипа отрезают начало.
    head_start: Time,
    name: Option<EffectName>,
    /// Папка, в которой лежит правка.
    folder: Option<FolderId>,
    /// Отметка общей правки; у остальных её нет.
    shared: Option<SharedEffect>,
}

essence::essence! {
    struct EffectInstance { id, kind, enabled, keyframes, masks, head_start, folder }
    apart {
        name: "подпись человека",
        shared: "где ещё стоит тот же эффект",
    }
}

/// Ключи ручек одного эффекта.
pub type EffectKeyframes = KnobKeyframes;

impl Inherit for EffectKind {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        match (self, then, now) {
            // Ручки одного и того же эффекта сливаются по одной.
            (Self::Catalog(own), Self::Catalog(then), Self::Catalog(now))
                if own.effect() == now.effect() && then.effect() == now.effect() =>
            {
                let values = pick_each(own.values(), then.values(), now.values());
                Self::Catalog(Settings::restored(now.effect().clone(), values))
            }
            _ => pick(self, then, now),
        }
    }
}

inherits!(EffectInstance {
    id, enabled, head_start, name, folder, shared;
    kind, keyframes, masks,
});

compares!(EffectInstance {
    enabled, head_start, name, folder, shared;
    // Ручки и их ключи называются по именам, а маски — объекты со своими номерами.
    id, kind, keyframes, masks
});

impl EffectInstance {
    /// Все отличия от `before`, вместе с ручками.
    pub(crate) fn all_changes_since(&self, before: &Self, detail: Detail) -> Vec<Property> {
        let mut changed = self.changed_since(before);
        match (self.kind.settings(), before.kind.settings()) {
            (Some(now), Some(then)) if self.kind.is_same_effect(&before.kind) => {
                let knobs = now.effect().knobs().iter().map(|knob| knob.id());
                let turned = knobs.filter(|knob| now.value(*knob) != then.value(*knob));
                let turned: Vec<_> = turned.map(Property::Knob).collect();
                // Другое издание того же эффекта или другая таблица цвета: ручки могли и остаться.
                let is_other = turned.is_empty() && self.kind != before.kind;
                changed.extend(is_other.then_some(Property::Field("kind")));
                changed.extend(turned);
            }
            _ => changed.extend((self.kind != before.kind).then_some(Property::Field("kind"))),
        }
        let keys = self
            .keyframes
            .curves_since(&before.keyframes, detail, |knob| knob);
        changed.extend(keys);
        changed
    }

    /// Та же правка с выбранным у `now`: ручками, кривыми, масками и остальным.
    pub(crate) fn with_taken(&self, now: &Self, picked: Picked<'_>) -> Self {
        let object = DocumentObject::Effect(self.id);
        let has = |property| picked.takes(object, property);
        let wanted = Wanted::of(&has);
        let mut own = self.clone();
        own.take(now, wanted);
        // Постоянные значения согласованы между собой и берутся вместе, а с ними и таблица цвета.
        let mut knobs = now
            .kind
            .settings()
            .into_iter()
            .flat_map(|settings| settings.effect().knobs());
        let takes_values = knobs.any(|knob| wanted.has(Property::Knob(knob.id())));
        if takes_values || wanted.has_field("kind") {
            own.kind = now.kind.clone();
        }
        own.keyframes.take(&now.keyframes, |knob| knob, wanted);
        own.masks
            .take(&now.masks, picked.order_of(object, "masks"), picked);
        own
    }
}

impl EffectInstance {
    pub(crate) fn new(id: EffectId, kind: EffectKind) -> Self {
        Self {
            id,
            kind,
            enabled: true,
            keyframes: EffectKeyframes::default(),
            masks: MaskStack::default(),
            head_start: Time::ZERO,
            name: None,
            folder: None,
            shared: None,
        }
    }

    pub(crate) const fn restored(
        id: EffectId,
        kind: EffectKind,
        enabled: bool,
        keyframes: EffectKeyframes,
        masks: MaskStack,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            keyframes,
            masks,
            head_start: Time::ZERO,
            name: None,
            folder: None,
            shared: None,
        }
    }

    #[must_use]
    pub(crate) fn named(mut self, name: Option<EffectName>) -> Self {
        self.name = name;
        self
    }

    /// Кладёт правку в папку из файла: сама папка восстанавливается вместе со стеком.
    #[must_use]
    pub(crate) const fn inside(mut self, folder: Option<FolderId>) -> Self {
        self.folder = folder;
        self
    }

    pub const fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    /// Имя, которое дал пользователь.
    pub const fn name(&self) -> Option<&EffectName> {
        self.name.as_ref()
    }

    /// Как правка называется в списке: своим именем или именем эффекта.
    pub fn title(&self) -> &str {
        self.name
            .as_ref()
            .map_or(self.kind.label(), EffectName::as_str)
    }

    /// Начинает эффект не с нуля. Раньше нуля эффект не начинается.
    #[must_use]
    pub(crate) fn started_before(mut self, head_start: Time) -> Self {
        self.head_start = head_start.max(Time::ZERO);
        self
    }

    pub const fn head_start(&self) -> Time {
        self.head_start
    }

    /// Начало клипа ушло на `by` вперёд, а с отрицательным `by` — назад: движение эффекта
    /// остаётся на своих кадрах.
    fn follow_start(&mut self, by: Time) {
        let moved = self.head_start.ticks().saturating_add(by.ticks());
        self.head_start = Time::from_ticks(moved.max(0));
    }

    pub const fn id(&self) -> EffectId {
        self.id
    }

    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

    /// Есть ли у эффекта свой расчёт: от него зависит, спрашивать ли у монтажа ветер.
    pub fn remembers(&self) -> bool {
        let settings = self.kind.settings();
        settings.is_some_and(|own| own.effect().machine().is_some())
    }

    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    pub const fn keyframes(&self) -> &EffectKeyframes {
        &self.keyframes
    }

    pub const fn masks(&self) -> &MaskStack {
        &self.masks
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut EffectKeyframes {
        &mut self.keyframes
    }

    pub(crate) const fn masks_mut(&mut self) -> &mut MaskStack {
        &mut self.masks
    }

    /// Описание ручки, если она у эффекта есть.
    pub fn knob(&self, key: Id) -> Option<&Knob> {
        self.kind.settings()?.effect().knob(key)
    }

    /// Меняются ли ручки эффекта со временем. Нет — достаточно посчитать их один раз.
    pub fn changes_over_time(&self) -> bool {
        self.keyframes.changes_over_time()
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой ручки нет.
    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let settings = self.kind.settings()?;
        let knob = settings.effect().knob(key)?;
        let own = settings.value(key)?;
        Some(self.keyframes.settle(key, knob, own, at))
    }

    /// Все ручки со значениями на момент `at` от начала клипа. `None` — описания эффекта нет.
    pub fn settings_at(&self, at: Time) -> Option<Settings> {
        let settings = self.kind.settings()?;
        Some(
            self.keyframes
                .moving()
                .fold(settings.clone(), |settings, key| {
                    let value = self.value_at(key, at);
                    // Дорожка могла остаться от ручки, которой в этой версии эффекта уже нет.
                    let changed = value.and_then(|value| settings.with_value(key, &value));
                    changed.unwrap_or(settings)
                }),
        )
    }

    /// Ручки, которые сейчас на что-то влияют, в порядке показа.
    pub fn shown_knobs(&self, at: Time) -> Vec<&Knob> {
        self.kind.shown_knobs_with(&|knob| {
            self.value_at(knob.id(), at)
                .unwrap_or_else(|| knob.default())
        })
    }

    /// Оставляет анимацию ручек отрезка `[start, end]`; его начало станет нулём.
    pub(crate) fn keep_animation(&mut self, start: Time, end: Time) {
        self.keyframes = self.keyframes.window(start, end);
        self.follow_start(start);
    }

    /// Оставляет ручку стоять на одном значении, что бы ни говорили её ключи.
    pub fn hold_still(&mut self, key: Id, value: &KnobValue) {
        self.keyframes.retain(|parameter| parameter != key);
        self.set_constant(key, value);
    }

    /// Ставит постоянное значение ручки. Неизвестная ручка ничего не меняет.
    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        if let Some(kind) = self.kind.with_value(key, value) {
            self.kind = kind;
        }
    }

    /// Ставит ручке ключ или меняет стоящий.
    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let settings = self.kind.settings();
        let knob = settings.and_then(|settings| settings.effect().knob(key));
        let knob = knob.ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(knob, at, value)
    }

    /// Правит уже стоящие ключи ручки.
    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let settings = self.kind.settings();
        let knob = settings.and_then(|settings| settings.effect().knob(key));
        self.keyframes.change_knob(key, knob, edit)
    }

    /// Есть ли у ручки ход между ключами. Без него плавность выбирать незачем.
    pub fn changes_smoothly(&self, key: Id) -> bool {
        self.knob(key).is_some_and(changes_smoothly)
    }
}

/// Место, на которое показали: склейка или свободный край клипа. Названо клипами, а не временем:
/// монтаж вокруг может сдвинуться. Переход стоит только на склейке, а край занимает движение клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Joint {
    /// На склейке двух соседних клипов; середина перехода — ровно на ней.
    Cut { outgoing: ClipId, incoming: ClipId },
    /// В начале клипа: он появляется из пустоты.
    Entrance(ClipId),
    /// В конце клипа: он уходит в пустоту.
    Exit(ClipId),
}

essence::essence! {
    enum Joint { Cut { outgoing, incoming }, Entrance(part), Exit(part) }
}

impl Joint {
    pub const fn outgoing(self) -> Option<ClipId> {
        match self {
            Self::Cut { outgoing, .. } | Self::Exit(outgoing) => Some(outgoing),
            Self::Entrance(_) => None,
        }
    }

    pub const fn incoming(self) -> Option<ClipId> {
        match self {
            Self::Cut { incoming, .. } | Self::Entrance(incoming) => Some(incoming),
            Self::Exit(_) => None,
        }
    }

    /// Один или оба клипа: чужих у перехода не бывает.
    pub fn clips(self) -> impl Iterator<Item = ClipId> {
        self.outgoing().into_iter().chain(self.incoming())
    }

    /// То же место у других клипов. `None` — хотя бы одному клипу замены нет.
    pub(crate) fn moved(self, place: impl Fn(ClipId) -> Option<ClipId>) -> Option<Self> {
        Some(match self {
            Self::Cut { outgoing, incoming } => Self::Cut {
                outgoing: place(outgoing)?,
                incoming: place(incoming)?,
            },
            Self::Entrance(clip) => Self::Entrance(place(clip)?),
            Self::Exit(clip) => Self::Exit(place(clip)?),
        })
    }
}

/// Переход между клипами или на краю одного клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    id: TransitionId,
    joint: Joint,
    duration: Time,
    /// Эффект для склейки или то, что известно об отсутствующем.
    kind: EffectKind,
}

essence::essence! {
    struct Transition { id, joint, duration, kind }
}

compares!(Transition { joint, duration, kind; id });

impl Transition {
    pub(crate) fn new(id: TransitionId, joint: Joint, duration: Time, kind: EffectKind) -> Self {
        Self {
            id,
            joint,
            duration,
            kind,
        }
    }

    pub const fn id(&self) -> TransitionId {
        self.id
    }

    pub const fn joint(&self) -> Joint {
        self.joint
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }

    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

    pub(crate) fn set_joint(&mut self, joint: Joint) {
        self.joint = joint;
    }

    pub(crate) fn set_kind(&mut self, kind: EffectKind) {
        self.kind = kind;
    }

    pub(crate) fn set_duration(&mut self, duration: Time) {
        self.duration = duration;
    }
}
