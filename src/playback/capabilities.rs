//! Возможность исполнения отделена от наличия данных и происхождения output.
//!
//! Отчёт не исполняет план, не открывает файлы и не выдаёт FrameOrigin. Origin
//! принадлежит реально полученному FrameImage. Даже Supported здесь — контракт
//! исполнителя, а не доказательство завершённого render/GPU submit.
use super::plan::track::{PlaybackClip, SelectedStream};
use super::plan::{PlaybackPlan, PlaybackSource};
use crate::model::creative::{EffectInstance, EffectKind, Transition, TransitionKind};
use crate::model::ids::{ClipId, EffectId, MediaId, TransitionId};
use crate::model::media::MediaKind;
use crate::model::project::ClipContent;
use std::collections::HashMap;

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
    /// Исходящий клип transition отсутствует в плане: нарушение инварианта плана,
    /// а не «обычное» требование. Такой элемент нельзя молча считать Required.
    MissingOutgoingClip,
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
        // Индексы строятся один раз: иначе поиск source/дорожки был бы O(n) на каждый клип.
        let sources = self.sources_by_media();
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
                    self.report_clip(executor, clip, usage, &sources, &mut entries);
                }
            }
        }
        let clip_usage = self.clip_usage_index();
        for transition in self.transitions() {
            // Dangling outgoing не прячется под Required по умолчанию: он получает
            // собственную причину и остаётся видимым в required_unavailable.
            let Some(&usage) = clip_usage.get(&transition.outgoing()) else {
                entries.push(Self::missing_outgoing_entry(transition));
                continue;
            };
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

    /// Первый source каждого media id (как и прежний линейный `find`).
    fn sources_by_media(&self) -> HashMap<MediaId, &PlaybackSource> {
        let mut index = HashMap::new();
        for source in self.sources() {
            index.entry(source.content_key().media()).or_insert(source);
        }
        index
    }

    /// Использование каждого клипа определяется его дорожкой.
    fn clip_usage_index(&self) -> HashMap<ClipId, CapabilityUse> {
        let mut index = HashMap::new();
        for track in self.visual().tracks().iter().chain(self.audio().tracks()) {
            let usage = if track.contributes_to_output() {
                CapabilityUse::Required
            } else {
                CapabilityUse::InactiveTrack
            };
            for clip in track.clips() {
                index.entry(clip.id()).or_insert(usage);
            }
        }
        index
    }

    fn missing_outgoing_entry(transition: &Transition) -> CapabilityEntry {
        CapabilityEntry {
            element: CapabilityElement::Transition(transition.id()),
            operation: CapabilityOperation::ApplyTransition,
            usage: CapabilityUse::Required,
            support: CapabilitySupport::Unavailable {
                reason: CapabilityReason::MissingOutgoingClip,
            },
        }
    }

    fn report_clip(
        &self,
        executor: &impl ExecutionCapabilities,
        clip: &PlaybackClip,
        usage: CapabilityUse,
        sources: &HashMap<MediaId, &PlaybackSource>,
        entries: &mut Vec<CapabilityEntry>,
    ) {
        let source = match clip.content() {
            ClipContent::Media(media) => sources.get(media).copied(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        creative::TransitionKind,
        media::MediaStreams,
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    };

    /// Transition без исходящего клипа в плане попадает в required_unavailable
    /// со своей причиной, а не маскируется под обычный Required.
    #[test]
    fn dangling_transition_is_reported_as_required_unavailable_with_own_reason() {
        let mut project = Project::new(ProjectSettings::default());
        let source = project
            .add_source(crate::model::media::MediaSourceSpec::new(
                "sound",
                MediaStreams {
                    video: false,
                    audio: true,
                },
                Time::from_ticks(10 * TICKS_PER_SECOND),
            ))
            .unwrap();
        let track = project.add_track(TrackKind::Audio, "audio");
        let clips: Vec<_> = (0..2)
            .map(|index| {
                project
                    .add_clip(
                        track,
                        ClipSpec::media_stream(
                            "audio",
                            source,
                            MediaKind::Audio,
                            TimeRange::new(
                                Time::from_ticks(index * 2 * TICKS_PER_SECOND),
                                Time::from_ticks((index + 1) * 2 * TICKS_PER_SECOND),
                            )
                            .unwrap(),
                            Time::ZERO,
                            Speed::NORMAL,
                        ),
                    )
                    .unwrap()
            })
            .collect();
        project
            .add_transition(
                clips[0],
                clips[1],
                Time::from_ticks(TICKS_PER_SECOND / 2),
                TransitionKind::TestCrossfade,
            )
            .unwrap();
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let transition = &plan.transitions()[0];
        // Обычный путь: исходящий клип найден в индексе дорожек.
        assert_eq!(
            plan.clip_usage_index().get(&transition.outgoing()),
            Some(&CapabilityUse::Required)
        );
        // Dangling-путь: запись формируется отдельной причиной.
        let entry = PlaybackPlan::missing_outgoing_entry(transition);
        assert_eq!(entry.usage, CapabilityUse::Required);
        assert_eq!(
            entry.support,
            CapabilitySupport::Unavailable {
                reason: CapabilityReason::MissingOutgoingClip
            }
        );
    }
}
