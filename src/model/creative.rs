//! Типизированные творческие данные проекта: текст, эффекты и переходы.
//!
//! Здесь намеренно нет «мешка параметров» или JSON внутри модели. Каждый тестовый provider
//! описан отдельным вариантом enum, поэтому неизвестная настройка сохраняется безопасно, но
//! не выглядит применённой рендерером. Реальные ML-задачи и GPU-compositor остаются за этой
//! границей: документ хранит намерение редактора, а capability provider честно сообщает UI,
//! может ли он показать лишь синтетический preview или вообще ничего не может выполнить.

use crate::model::ids::{ClipId, EffectId, IdAllocator, TransitionId};
use crate::model::time::Time;

/// Минимальное выравнивание текста внутри его области.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

/// Цвет текста в sRGB. Отдельный тип не даёт перепутать его с цветом панели или источника.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextColor {
    red: u8,
    green: u8,
    blue: u8,
    alpha: u8,
}

impl TextColor {
    /// Белый непрозрачный текст — безопасный стартовый стиль нового титра.
    pub const WHITE: Self = Self {
        red: u8::MAX,
        green: u8::MAX,
        blue: u8::MAX,
        alpha: u8::MAX,
    };

    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    pub const fn red(self) -> u8 {
        self.red
    }

    pub const fn green(self) -> u8 {
        self.green
    }

    pub const fn blue(self) -> u8 {
        self.blue
    }

    pub const fn alpha(self) -> u8 {
        self.alpha
    }
}

/// Минимальный стиль именно текстового клипа. Transform клипа остаётся в `ClipStyle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStyle {
    font_size_points: u16,
    color: TextColor,
    alignment: TextAlignment,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size_points: 48,
            color: TextColor::WHITE,
            alignment: TextAlignment::Center,
        }
    }
}

impl TextStyle {
    pub const fn new(font_size_points: u16, color: TextColor, alignment: TextAlignment) -> Self {
        Self {
            font_size_points,
            color,
            alignment,
        }
    }

    pub const fn font_size_points(self) -> u16 {
        self.font_size_points
    }

    pub const fn color(self) -> TextColor {
        self.color
    }

    pub const fn alignment(self) -> TextAlignment {
        self.alignment
    }
}

/// Происхождение subtitle остаётся фактом документа, а не декоративной подписью панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleOrigin {
    Manual,
    /// Результат контракта auto-caption без ML: UI обязан помечать его как synthetic mock.
    AutoCaptionMock,
}

/// Назначение текстового клипа. Manual text и subtitles больше не смешиваются в одном шаблоне.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Title,
    Subtitle { origin: SubtitleOrigin },
}

/// Текстовые свойства, принадлежащие одному текстовому клипу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPresentation {
    kind: TextKind,
    style: TextStyle,
}

impl TextPresentation {
    pub fn title() -> Self {
        Self {
            kind: TextKind::Title,
            style: TextStyle::default(),
        }
    }

    pub fn subtitle(origin: SubtitleOrigin) -> Self {
        Self {
            kind: TextKind::Subtitle { origin },
            style: TextStyle::default(),
        }
    }

    pub const fn new(kind: TextKind, style: TextStyle) -> Self {
        Self { kind, style }
    }

    pub const fn kind(self) -> TextKind {
        self.kind
    }

    pub const fn style(self) -> TextStyle {
        self.style
    }

    pub(crate) fn set_style(&mut self, style: TextStyle) {
        self.style = style;
    }
}

/// Вкладка, к которой относится instance. Порядок всех instances остаётся единым у клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectCategory {
    Effect,
    Filter,
}

/// Честный статус рендеринга сохранённого instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectRenderSupport {
    /// Панель может показать только синтетический swatch/preview; compositor настройку не применял.
    SyntheticPreview,
    /// Настройка сохранена для совместимости, но в этом приложении отсутствует renderer.
    Unavailable,
}

/// Небольшой типизированный набор тестовых effects вместо универсальной схемы параметров.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectKind {
    /// Тестовый effect с явно названной силой тонирования от 0 до 100 процентов.
    TestTint { strength_percent: u8 },
    /// Тестовый чёрно-белый filter без произвольного набора ключей.
    TestMonochrome,
    /// Тестовый filter с явно названной силой виньетки.
    TestVignette { strength_percent: u8 },
    /// Неизвестный вид из старого/чужого файла. Он сохраняется и выключается безопасно.
    Unknown {
        provider_id: String,
        kind_id: String,
    },
}

impl EffectKind {
    pub const fn category(&self) -> EffectCategory {
        match self {
            Self::TestTint { .. } => EffectCategory::Effect,
            Self::TestMonochrome | Self::TestVignette { .. } => EffectCategory::Filter,
            Self::Unknown { .. } => EffectCategory::Effect,
        }
    }

    pub const fn render_support(&self) -> EffectRenderSupport {
        match self {
            Self::TestTint { .. } | Self::TestMonochrome | Self::TestVignette { .. } => {
                EffectRenderSupport::SyntheticPreview
            }
            Self::Unknown { .. } => EffectRenderSupport::Unavailable,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::TestTint { .. } => "Test tint",
            Self::TestMonochrome => "Test monochrome",
            Self::TestVignette { .. } => "Test vignette",
            Self::Unknown { kind_id, .. } => kind_id,
        }
    }
}

/// Один instance effect с устойчивой идентичностью и отдельным enable-state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectInstance {
    id: EffectId,
    kind: EffectKind,
    enabled: bool,
}

impl EffectInstance {
    pub(crate) const fn new(id: EffectId, kind: EffectKind) -> Self {
        Self {
            id,
            kind,
            enabled: true,
        }
    }

    pub(crate) const fn restored(id: EffectId, kind: EffectKind, enabled: bool) -> Self {
        Self { id, kind, enabled }
    }

    pub const fn id(&self) -> EffectId {
        self.id
    }

    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

    pub const fn enabled(&self) -> bool {
        self.enabled
    }
}

/// Куда переставить instance без неясного числового индекса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPlacement {
    Before(EffectId),
    Last,
}

/// Упорядоченный стек instances клипа. Порядок — это данные документа и переживает Save/Open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectStack {
    instances: Vec<EffectInstance>,
}

impl EffectStack {
    pub fn instances(&self) -> &[EffectInstance] {
        &self.instances
    }

    pub fn instance(&self, id: EffectId) -> Option<&EffectInstance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub(crate) fn add(&mut self, id: EffectId, kind: EffectKind) {
        self.instances.push(EffectInstance::new(id, kind));
    }

    pub(crate) fn set_enabled(&mut self, id: EffectId, enabled: bool) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.enabled == enabled {
            return Some(false);
        }
        instance.enabled = enabled;
        Some(true)
    }

    pub(crate) fn replace_kind(&mut self, id: EffectId, kind: EffectKind) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.kind == kind {
            return Some(false);
        }
        instance.kind = kind;
        Some(true)
    }

    pub(crate) fn remove(&mut self, id: EffectId) -> Option<EffectInstance> {
        let position = self
            .instances
            .iter()
            .position(|instance| instance.id == id)?;
        Some(self.instances.remove(position))
    }

    pub(crate) fn move_to(&mut self, id: EffectId, placement: EffectPlacement) -> Option<bool> {
        let from = self
            .instances
            .iter()
            .position(|instance| instance.id == id)?;
        let (mut to, moves_to_last) = match placement {
            EffectPlacement::Before(other) => (
                self.instances.iter().position(|item| item.id == other)?,
                false,
            ),
            EffectPlacement::Last => (self.instances.len().saturating_sub(1), true),
        };
        if from == to {
            return Some(false);
        }
        let instance = self.instances.remove(from);
        if from < to && !moves_to_last {
            to = to.saturating_sub(1);
        }
        self.instances.insert(to, instance);
        Some(true)
    }

    pub(crate) fn from_instances(instances: Vec<EffectInstance>) -> Self {
        Self { instances }
    }

    /// Создаёт независимую копию эффектов для вставленного клипа.
    ///
    /// ID instance-ов адресуют конкретный стек клипа. Их нельзя переносить вместе с копией,
    /// иначе команда редактирования эффекта могла бы обратиться сразу к двум разным клипам.
    pub(crate) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        Self::from_instances(
            self.instances
                .iter()
                .map(|instance| {
                    EffectInstance::restored(ids.effect(), instance.kind.clone(), instance.enabled)
                })
                .collect(),
        )
    }
}

/// Типизированный тестовый transition. Unknown не притворяется результатом compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionKind {
    TestCrossfade,
    Unknown {
        provider_id: String,
        kind_id: String,
    },
}

impl TransitionKind {
    pub const fn render_support(&self) -> EffectRenderSupport {
        match self {
            Self::TestCrossfade => EffectRenderSupport::SyntheticPreview,
            Self::Unknown { .. } => EffectRenderSupport::Unavailable,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::TestCrossfade => "Test crossfade",
            Self::Unknown { kind_id, .. } => kind_id,
        }
    }
}

/// Переход привязан к конкретной границе двух клипов, а не к неустойчивому месту на дорожке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    id: TransitionId,
    outgoing: ClipId,
    incoming: ClipId,
    duration: Time,
    kind: TransitionKind,
}

impl Transition {
    pub(crate) const fn new(
        id: TransitionId,
        outgoing: ClipId,
        incoming: ClipId,
        duration: Time,
        kind: TransitionKind,
    ) -> Self {
        Self {
            id,
            outgoing,
            incoming,
            duration,
            kind,
        }
    }

    pub const fn id(&self) -> TransitionId {
        self.id
    }

    pub const fn outgoing(&self) -> ClipId {
        self.outgoing
    }

    pub const fn incoming(&self) -> ClipId {
        self.incoming
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }

    pub const fn kind(&self) -> &TransitionKind {
        &self.kind
    }

    pub(crate) fn set_duration(&mut self, duration: Time) {
        self.duration = duration;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::IdAllocator;

    #[test]
    fn moving_an_effect_keeps_its_identity_and_all_other_instances() {
        let mut ids = IdAllocator::default();
        let first = ids.effect();
        let second = ids.effect();
        let third = ids.effect();
        let mut stack = EffectStack::default();
        stack.add(first, EffectKind::TestMonochrome);
        stack.add(
            second,
            EffectKind::TestTint {
                strength_percent: 25,
            },
        );
        stack.add(
            third,
            EffectKind::TestVignette {
                strength_percent: 30,
            },
        );

        assert_eq!(
            stack.move_to(third, EffectPlacement::Before(first)),
            Some(true)
        );
        assert_eq!(
            stack
                .instances()
                .iter()
                .map(EffectInstance::id)
                .collect::<Vec<_>>(),
            vec![third, first, second]
        );
        assert_eq!(stack.instance(second).unwrap().kind().label(), "Test tint");
    }

    #[test]
    fn unknown_effect_is_explicitly_unavailable_instead_of_claiming_rendering() {
        let unknown = EffectKind::Unknown {
            provider_id: "third-party".to_string(),
            kind_id: "future-glow".to_string(),
        };
        assert_eq!(unknown.render_support(), EffectRenderSupport::Unavailable);
    }
}
