//! Корреляция не зависит от пути файла, позиции UI или совпадения MediaId.
use crate::editor::DocumentRevision;
use crate::model::ids::ClipId;
use crate::playback::seek::SeekKey;
pub use player_core::MediaInstanceId;
use std::num::NonZeroU64;

/// Типизированный счётчик выдаёт значения без wrap и повторного использования.
#[derive(Debug)]
pub struct IdentitySequence<T> {
    last: u64,
    marker: std::marker::PhantomData<T>,
}
impl<T> Default for IdentitySequence<T> {
    fn default() -> Self {
        Self {
            last: 0,
            marker: std::marker::PhantomData,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityExhausted;

macro_rules! identity {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(NonZeroU64);
        impl IdentitySequence<$name> {
            pub fn issue(&mut self) -> Result<$name, IdentityExhausted> {
                let next = self.last.checked_add(1).ok_or(IdentityExhausted)?;
                self.last = next;
                Ok($name(
                    NonZeroU64::new(next).expect("checked successor ненулевой"),
                ))
            }
        }
    };
}
identity!(DocumentIdentity);
identity!(PlanGeneration);
identity!(WorkerSession);
identity!(CommandId);
identity!(FrameSequence);
identity!(SnapshotSequence);

/// New/Open получают новую identity даже при одинаковой начальной revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanIdentity {
    pub document: DocumentIdentity,
    pub revision: DocumentRevision,
    pub generation: PlanGeneration,
}
/// Один клип и установленный media instance внутри конкретной worker session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceIdentity {
    pub plan: PlanIdentity,
    pub session: WorkerSession,
    pub clip: ClipId,
    pub media: MediaInstanceId,
}
/// До первого seek есть самостоятельная эпоха; None не означает «любой seek».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekEpoch {
    Initial,
    Seek(SeekKey),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamIdentity {
    pub source: SourceIdentity,
    pub seek: SeekEpoch,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exhaustion_preserves_identity_instead_of_wrapping() {
        let mut sequence = IdentitySequence::<DocumentIdentity> {
            last: u64::MAX - 1,
            marker: std::marker::PhantomData,
        };
        let final_id = sequence.issue().unwrap();
        assert_eq!(final_id.0.get(), u64::MAX);
        assert_eq!(sequence.issue(), Err(IdentityExhausted));
        assert_eq!(sequence.issue(), Err(IdentityExhausted));
    }
}
