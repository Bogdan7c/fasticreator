//! Приёмник владеет только корреляцией потока. Не меняет clock/seek acceptance/GPU.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    WrongIdentity,
    DuplicateOrReordered,
    UnknownPts,
    InconsistentCoverage,
    Closed,
}
#[derive(Debug, PartialEq)]
pub enum EventAcceptance<Frame> {
    Accepted(PlaybackEvent<Frame>),
    Rejected {
        reason: RejectReason,
        event: PlaybackEvent<Frame>,
    },
}
/// Проверка identities идёт до S06 SeekAcceptance; даже rejected payload возвращается caller.
/// Ack дедуплицируется host-ом через request-owned receipt, не frame sequence.
pub struct StreamReceiver {
    identity: StreamIdentity,
    last_frame: Option<FrameSequence>,
    last_snapshot: Option<SnapshotSequence>,
    closed: bool,
}
impl StreamReceiver {
    pub fn new(identity: StreamIdentity) -> Self {
        Self {
            identity,
            last_frame: None,
            last_snapshot: None,
            closed: false,
        }
    }
    pub fn identity(&self) -> StreamIdentity {
        self.identity
    }
    /// Новая эпоха устанавливается host-ом; terminal/refusal старой не закрывает новую.
    pub fn replace_stream(&mut self, identity: StreamIdentity) {
        *self = Self::new(identity);
    }
    pub fn accept<Frame>(&mut self, event: PlaybackEvent<Frame>) -> EventAcceptance<Frame> {
        let rejection = if event.identity != self.identity {
            Some(RejectReason::WrongIdentity)
        } else if self.closed
            && !matches!(
                event.body,
                EventBody::Ack { .. } | EventBody::SeekRefused(_)
            )
        {
            // EOF закрывает кадры, но не request-owned подтверждения: owner мог
            // опубликовать их раньше, а transport доставить после terminal потока.
            Some(RejectReason::Closed)
        } else {
            match &event.body {
                EventBody::Frame(frame) => {
                    if self.last_frame.is_some_and(|last| frame.sequence <= last) {
                        Some(RejectReason::DuplicateOrReordered)
                    } else if frame.timestamp == FrameTimestamp::Unknown {
                        Some(RejectReason::UnknownPts)
                    } else if frame.coverage.is_some_and(|coverage| {
                        frame.timestamp != FrameTimestamp::Known(coverage.start())
                    }) {
                        Some(RejectReason::InconsistentCoverage)
                    } else {
                        self.last_frame = Some(frame.sequence);
                        None
                    }
                }
                EventBody::Snapshot(snapshot) => {
                    if self
                        .last_snapshot
                        .is_some_and(|last| snapshot.sequence <= last)
                    {
                        Some(RejectReason::DuplicateOrReordered)
                    } else {
                        self.last_snapshot = Some(snapshot.sequence);
                        None
                    }
                }
                // Owner ack не завершает поток и не подтверждает показ seek-кадра.
                EventBody::Ack { .. } | EventBody::SeekRefused(_) => None,
                EventBody::Terminal(_) => {
                    self.closed = true;
                    None
                }
            }
        };
        match rejection {
            Some(reason) => EventAcceptance::Rejected { reason, event },
            None => EventAcceptance::Accepted(event),
        }
    }
}
