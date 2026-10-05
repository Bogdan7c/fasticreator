//! Возможность исполнения отделена от наличия данных и происхождения output.
//!
//! Отчёт не исполняет план, не открывает файлы и не выдаёт FrameOrigin. Origin
//! принадлежит реально полученному FrameImage. Даже Supported здесь — контракт
//! исполнителя, а не доказательство завершённого render/GPU submit.
use super::plan::track::{PlaybackClip, SelectedStream};
use super::plan::{PlaybackPlan, PlaybackSource};
use crate::model::creative::{EffectInstance, EffectKind, Transition, TransitionKind};
use crate::model::ids::{ClipId, EffectId, TransitionId};
use crate::model::media::MediaKind;
use crate::model::project::ClipContent;

/// Конкретный объект отчёта; эффекты адресуются внутри собственного экземпляра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityElement {
    Plan,
    Clip(ClipId),
    Effect { clip: ClipId, effect: EffectId },
    Transition(TransitionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityOperation {
    ActiveQueries,
    KeyframeEvaluation,
    DecodeVideo,
    DecodeAudio,
    RenderText,
    ApplyVisualStyle,
    ApplyAudioStyle,
    ComposeLayers,
    MixAudio,
    ApplyEffect,
    ApplyTransition,
}

/// Причины не включают private paths и не сводят unknown/absence к одному bool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityReason {
    ExecutorNotConnected,
    MissingSource,
    MissingAssetPath,
    UnknownEffect,
    UnknownTransition,
    UnsupportedOperation,
    /// Объяснение конкретного provider-а (без sensitive locator).
    Provider(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilitySupport {
    Supported,
    Simulated { reason: CapabilityReason },
    Unavailable { reason: CapabilityReason },
}

/// Выключенные настройки тоже остаются в отчёте. Они не блокируют output, но
/// их неизвестный kind не превращается в supported из-за временного выключения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityUse {
    Required,
    InactiveTrack,
    DisabledEffect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityEntry {
    pub element: CapabilityElement,
    pub operation: CapabilityOperation,
    pub usage: CapabilityUse,
    pub support: CapabilitySupport,
}

/// Provider получает полный read-only subject: обе оси/crop, keyframes, streams,
/// effects и metadata доступны без внутренних полей другого владельца.
#[derive(Debug, Clone, Copy)]
pub enum CapabilitySubject<'plan> {
    Plan(&'plan PlaybackPlan),
    Clip {
        clip: &'plan PlaybackClip,
        source: Option<&'plan PlaybackSource>,
    },
    Effect {
        clip: &'plan PlaybackClip,
        effect: &'plan EffectInstance,
    },
    Transition(&'plan Transition),
}

/// Возможности конкретного исполнителя. Реализация обязана различать имитацию
/// и реальное исполнение, а report всегда сохраняет unavailable элементы.
/// Это read-only запрос: lifecycle, clock и release не принадлежат этой границе.
pub trait ExecutionCapabilities {
    fn assess(
        &self,
        operation: CapabilityOperation,
        subject: CapabilitySubject<'_>,
    ) -> CapabilitySupport;
}

/// Честный профиль текущей подготовки: runtime compositor/mixer/decoder ещё нет.
pub struct PreparationCapabilities;
impl ExecutionCapabilities for PreparationCapabilities {
    fn assess(&self, _: CapabilityOperation, _: CapabilitySubject<'_>) -> CapabilitySupport {
        CapabilitySupport::Unavailable {
            reason: CapabilityReason::ExecutorNotConnected,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityReport {
    entries: Vec<CapabilityEntry>,
}
impl CapabilityReport {
    pub fn entries(&self) -> &[CapabilityEntry] {
        &self.entries
    }

    /// Требуемые отказы не исчезают при фильтрации активных дорожек. Метод не
    /// считает simulated работой настоящего renderer; это отдельный статус.
    pub fn required_unavailable(&self) -> impl Iterator<Item = &CapabilityEntry> {
        self.entries.iter().filter(|entry| {
            entry.usage == CapabilityUse::Required
                && matches!(entry.support, CapabilitySupport::Unavailable { .. })
        })
    }
}

impl PlaybackPlan {
    /// Полный отчёт всего плана, не зависящий от playhead, selection или viewport.
    /// Не добавляет временные окна transitions: anchor semantics ещё не определены.
    pub fn capability_report(&self, executor: &impl ExecutionCapabilities) -> CapabilityReport {
        let mut entries = Vec::new();
        for operation in [
            CapabilityOperation::ActiveQueries,
            CapabilityOperation::KeyframeEvaluation,
        ] {
            entries.push(CapabilityEntry {
                element: CapabilityElement::Plan,
                operation,
                usage: CapabilityUse::Required,
                support: CapabilitySupport::Supported,
            });
        }
        for (branch, output_operation) in [
            (self.visual(), CapabilityOperation::ComposeLayers),
            (self.audio(), CapabilityOperation::MixAudio),
        ] {
            // Даже один слой требует visual consumer, один звук — общего выхода.
            // Пустая/выключенная ветвь не требует несуществующего execution.
            if branch.tracks().iter().any(|track| {
                let enabled = track.contributes_to_output();
                enabled && !track.clips().is_empty()
            }) {
                entries.push(CapabilityEntry {
                    element: CapabilityElement::Plan,
                    operation: output_operation,
                    usage: CapabilityUse::Required,
                    support: executor.assess(output_operation, CapabilitySubject::Plan(self)),
                });
            }
            for track in branch.tracks() {
                let enabled = track.contributes_to_output();
                let usage = if enabled {
                    CapabilityUse::Required
                } else {
                    CapabilityUse::InactiveTrack
                };
                for clip in track.clips() {
                    self.report_clip(executor, clip, usage, &mut entries);
                }
            }
        }
        for transition in self.transitions() {
            let usage = self
                .visual()
                .tracks()
                .iter()
                .chain(self.audio().tracks())
                .find(|track| {
                    track
                        .clips()
                        .iter()
                        .any(|clip| clip.id() == transition.outgoing())
                })
                .map(|track| {
                    if track.contributes_to_output() {
                        CapabilityUse::Required
                    } else {
                        CapabilityUse::InactiveTrack
                    }
                })
                .unwrap_or(CapabilityUse::Required);
            let support = match transition.kind() {
                TransitionKind::Unknown { .. } => CapabilitySupport::Unavailable {
                    reason: CapabilityReason::UnknownTransition,
                },
                _ => executor.assess(
                    CapabilityOperation::ApplyTransition,
                    CapabilitySubject::Transition(transition),
                ),
            };
            entries.push(CapabilityEntry {
                element: CapabilityElement::Transition(transition.id()),
                operation: CapabilityOperation::ApplyTransition,
                usage,
                support,
            });
        }
        CapabilityReport { entries }
    }

    fn report_clip(
        &self,
        executor: &impl ExecutionCapabilities,
        clip: &PlaybackClip,
        usage: CapabilityUse,
        entries: &mut Vec<CapabilityEntry>,
    ) {
        let source = match clip.content() {
            ClipContent::Media(media) => self
                .sources()
                .iter()
                .find(|source| source.content_key().media() == *media),
            ClipContent::Text { .. } => None,
        };
        let (content_operation, style_operation) = match clip.selected_stream() {
            SelectedStream::Media(MediaKind::Video) => (
                CapabilityOperation::DecodeVideo,
                CapabilityOperation::ApplyVisualStyle,
            ),
            SelectedStream::Media(MediaKind::Audio) => (
                CapabilityOperation::DecodeAudio,
                CapabilityOperation::ApplyAudioStyle,
            ),
            SelectedStream::GeneratedText => (
                CapabilityOperation::RenderText,
                CapabilityOperation::ApplyVisualStyle,
            ),
        };
        let subject = CapabilitySubject::Clip { clip, source };
        // При отсутствии source запрос real decode невозможен. Отсутствующий path
        // запрещает Supported, но управляемая simulation может работать без файла.
        let mut content_support = executor.assess(content_operation, subject);
        if matches!(clip.content(), ClipContent::Media(_)) {
            content_support = match source {
                None => CapabilitySupport::Unavailable {
                    reason: CapabilityReason::MissingSource,
                },
                Some(source)
                    if source.resolved().asset_path().is_none()
                        && matches!(content_support, CapabilitySupport::Supported) =>
                {
                    CapabilitySupport::Unavailable {
                        reason: CapabilityReason::MissingAssetPath,
                    }
                }
                _ => content_support,
            };
        }
        entries.push(CapabilityEntry {
            element: CapabilityElement::Clip(clip.id()),
            operation: content_operation,
            usage,
            support: content_support,
        });
        entries.push(CapabilityEntry {
            element: CapabilityElement::Clip(clip.id()),
            operation: style_operation,
            usage,
            support: executor.assess(style_operation, subject),
        });
        for effect in clip.effects().instances() {
            let support = match effect.kind() {
                EffectKind::Unknown { .. } => CapabilitySupport::Unavailable {
                    reason: CapabilityReason::UnknownEffect,
                },
                _ => executor.assess(
                    CapabilityOperation::ApplyEffect,
                    CapabilitySubject::Effect { clip, effect },
                ),
            };
            entries.push(CapabilityEntry {
                element: CapabilityElement::Effect {
                    clip: clip.id(),
                    effect: effect.id(),
                },
                operation: CapabilityOperation::ApplyEffect,
                usage: if effect.enabled() {
                    usage
                } else {
                    CapabilityUse::DisabledEffect
                },
                support,
            });
        }
    }
}
