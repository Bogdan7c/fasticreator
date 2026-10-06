//! Донорские receipts остаются authoritative; wrapper никогда не ждёт owner turn.
use super::*;
use player_core::{
    ExactMediaTransportReceipt, ExactMediaTransportReceiptError, ExactTimelineSeekReceipt,
    ExactTimelineSeekReceiptError,
};

pub enum OwnerReceipt {
    Transport(ExactMediaTransportReceipt),
    Seek(ExactTimelineSeekReceipt),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptError {
    WrongInstance,
    Transport(ExactMediaTransportReceiptError),
    Seek(ExactTimelineSeekReceiptError),
}
#[derive(Debug, Clone, PartialEq)]
pub enum ReceiptPoll {
    Pending,
    Outcome(CommandOutcome),
    Failed(ReceiptError),
    Consumed,
}
/// Связывает receipt с исходным envelope, а не latest worker snapshot.
/// После одного terminal owner outcome канал больше не опрашивается как disconnect.
pub struct CorrelatedReceipt {
    command: CommandId,
    identity: StreamIdentity,
    receipt: Option<OwnerReceipt>,
}
impl CorrelatedReceipt {
    pub fn new(
        command: CommandId,
        identity: StreamIdentity,
        receipt: OwnerReceipt,
    ) -> Result<Self, ReceiptError> {
        let instance = match &receipt {
            OwnerReceipt::Transport(receipt) => receipt.media_instance_id(),
            OwnerReceipt::Seek(receipt) => receipt.media_instance_id(),
        };
        if instance != identity.source.media {
            return Err(ReceiptError::WrongInstance);
        }
        Ok(Self {
            command,
            identity,
            receipt: Some(receipt),
        })
    }
    pub fn command(&self) -> CommandId {
        self.command
    }
    pub fn identity(&self) -> StreamIdentity {
        self.identity
    }
    pub fn try_take_outcome(&mut self) -> ReceiptPoll {
        let Some(receipt) = &self.receipt else {
            return ReceiptPoll::Consumed;
        };
        let result = match receipt {
            OwnerReceipt::Transport(receipt) => receipt
                .try_take_outcome()
                .map(|outcome| outcome.map(CommandOutcome::Transport))
                .map_err(ReceiptError::Transport),
            OwnerReceipt::Seek(receipt) => receipt
                .try_take_outcome()
                .map(|outcome| outcome.map(CommandOutcome::Seek))
                .map_err(ReceiptError::Seek),
        };
        match result {
            Ok(None) => ReceiptPoll::Pending,
            Ok(Some(outcome)) => {
                self.receipt = None;
                ReceiptPoll::Outcome(outcome)
            }
            Err(error) => {
                self.receipt = None;
                ReceiptPoll::Failed(error)
            }
        }
    }
}
