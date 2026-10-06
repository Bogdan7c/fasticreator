//! Приёмка seek одного instance. Video ждёт coverage кадра; audio — exact owner
//! outcome команды. Здесь нет worker, часов или GPU leases.
use super::{
    plan::track::PlaybackClip,
    time::{ClipTimeMapping, FrameCoverage, FrameTimestamp, ProjectTime, SourceTime, TimeError},
};
use crate::model::ids::ClipId;

/// Ключ принадлежит одному долгоживущему владельцу приёмки; не сбрасывается при замене plan.
/// Полные document/session/media identities добавляет protocol S10 перед вызовом этой границы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekKey {
    clip: ClipId,
    generation: u64,
}
impl SeekKey {
    /// Клип определяется ключом цели: caller не может направить её другому worker.
    pub fn clip(self) -> ClipId {
        self.clip
    }
}

/// Запрошенная позиция и её source projection сохраняются отдельно от кадра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekTarget {
    pub key: SeekKey,
    pub project: ProjectTime,
    pub source: SourceTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeekError {
    OutsideClip,
    GenerationExhausted,
    Time(TimeError),
}

/// Терминальный ответ исполнителя снимает ожидание, даже если кадра не было.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeekRefusal {
    SourceUnavailable,
    EndOfStream,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoredFrame {
    NoPendingSeek,
    Stale,
    UnknownPts,
    MissingCoverage,
    InconsistentCoverage,
    BeforeTarget,
    AfterTarget,
    AwaitingAudioOutcome,
}

/// Единственный payload, который разрешено передать presentation consumer.
/// shown_project — проекция actual PTS; она может лежать раньше trim/start.
#[derive(Debug, PartialEq)]
pub struct AcceptedFrame<Frame> {
    pub target: SeekTarget,
    pub actual_source: SourceTime,
    pub shown_project: ProjectTime,
    pub frame: Frame,
}

#[derive(Debug, PartialEq)]
pub enum FrameAcceptance<Frame> {
    Ignored {
        reason: IgnoredFrame,
        frame: Frame,
    },
    Ready(AcceptedFrame<Frame>),
    Failed {
        target: SeekTarget,
        error: TimeError,
        frame: Frame,
    },
}

#[derive(Debug, Clone, Copy)]
struct PendingSeek {
    target: SeekTarget,
    mapping: ClipTimeMapping,
    completion: CompletionGate,
}
#[derive(Debug, Clone, Copy)]
enum CompletionGate {
    VideoFrame,
    AudioCommand,
}

/// Владеет только поколениями запросов и ожиданием подходящего кадра.
#[derive(Debug, Default)]
pub struct SeekAcceptance {
    generation: u64,
    pending: Option<PendingSeek>,
}

impl SeekAcceptance {
    pub fn pending(&self) -> Option<SeekTarget> {
        self.pending.map(|pending| pending.target)
    }

    /// Новый валидный запрос заменяет прежний; ошибочный не портит существующее ожидание.
    pub fn request(
        &mut self,
        clip: &PlaybackClip,
        at: ProjectTime,
    ) -> Result<SeekTarget, SeekError> {
        let mapping = clip.time_mapping();
        if !mapping.contains(at) {
            return Err(SeekError::OutsideClip);
        }
        let source = mapping
            .source_at(at)
            .map_err(|error| SeekError::Time(error.into()))?;
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(SeekError::GenerationExhausted)?;
        let target = SeekTarget {
            key: SeekKey {
                clip: clip.id(),
                generation,
            },
            project: at,
            source,
        };
        self.generation = generation;
        let completion = match clip.selected_stream() {
            super::plan::track::SelectedStream::Media(crate::model::media::MediaKind::Audio) => {
                CompletionGate::AudioCommand
            }
            _ => CompletionGate::VideoFrame,
        };
        self.pending = Some(PendingSeek {
            target,
            mapping,
            completion,
        });
        Ok(target)
    }
    /// Только audio может завершить контрольный seek по Applied owner outcome.
    /// Video ack не доказывает показ кадра и не снимает pending. Caller сначала
    /// проверяет полные stream identities и сам authoritative outcome.
    pub fn acknowledge_audio(&mut self, key: SeekKey) -> Option<SeekTarget> {
        let pending = self.pending?;
        if pending.target.key != key || !matches!(pending.completion, CompletionGate::AudioCommand)
        {
            return None;
        }
        self.pending = None;
        Some(pending.target)
    }

    /// Early/stale/unknown не доходят до consumer и оставляют текущий запрос pending.
    /// Все исходы возвращают payload caller-у: приёмка не скрывает release GPU leases.
    pub fn accept<Frame>(
        &mut self,
        key: SeekKey,
        pts: FrameTimestamp,
        coverage: Option<FrameCoverage>,
        frame: Frame,
    ) -> FrameAcceptance<Frame> {
        let Some(pending) = self.pending else {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::NoPendingSeek,
                frame,
            };
        };
        if key != pending.target.key {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::Stale,
                frame,
            };
        }
        if matches!(pending.completion, CompletionGate::AudioCommand) {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::AwaitingAudioOutcome,
                frame,
            };
        }
        let FrameTimestamp::Known(actual_source) = pts else {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::UnknownPts,
                frame,
            };
        };
        let Some(coverage) = coverage else {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::MissingCoverage,
                frame,
            };
        };
        if coverage.start() != actual_source {
            return FrameAcceptance::Ignored {
                reason: IgnoredFrame::InconsistentCoverage,
                frame,
            };
        }
        if !coverage.contains(pending.target.source) {
            let reason = if coverage.end() <= pending.target.source {
                IgnoredFrame::BeforeTarget
            } else {
                IgnoredFrame::AfterTarget
            };
            return FrameAcceptance::Ignored { reason, frame };
        }
        // Ошибка проекции терминальна: не оставляем ожидание, которое уже не может завершиться.
        self.pending = None;
        match pending.mapping.project_at(actual_source) {
            Ok(shown_project) => FrameAcceptance::Ready(AcceptedFrame {
                target: pending.target,
                actual_source,
                shown_project,
                frame,
            }),
            Err(error) => FrameAcceptance::Failed {
                target: pending.target,
                error: error.into(),
                frame,
            },
        }
    }

    /// Stale отказ не снимает новый seek. Причина возвращается владельцу наблюдаемого состояния.
    pub fn refuse(
        &mut self,
        key: SeekKey,
        reason: SeekRefusal,
    ) -> Option<(SeekTarget, SeekRefusal)> {
        let pending = self.pending?;
        if pending.target.key != key {
            return None;
        }
        self.pending = None;
        Some((pending.target, reason))
    }
}

#[cfg(test)]
mod tests;
