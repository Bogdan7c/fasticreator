//! События. Поток один и пронумерован; клиент видит те, на которые подписан и имеет право.
use crate::{
    ClientId, EventNumber, Grant, Job, OperationId, Refusal, Revision, Shown, Touched, VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Topic {
    /// Подтверждённые правки, варианты, сохранение.
    Document,
    Jobs,
    Playback,
    Frames,
    Clients,
    Diagnostics,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub number: EventNumber,
    /// Чьё действие к этому привело. `None` — само ядро.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<OperationId>,
    #[serde(flatten)]
    pub body: EventBody,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
#[non_exhaustive]
pub enum EventBody {
    Edited {
        variant: VariantId,
        revision: Revision,
        label: String,
        touched: Vec<Touched>,
    },
    /// Правку сняли или вернули. Это новая версия, а не возврат номера.
    Undone {
        variant: VariantId,
        revision: Revision,
        undone: OperationId,
        touched: Vec<Touched>,
    },
    VariantsChanged,
    Saved {
        variant: VariantId,
        revision: Revision,
    },
    Job {
        job: Box<Job>,
    },
    Playback {
        state: Value,
    },
    /// Судьба кадра. `late_by_us` — на сколько он опоздал, если опоздал.
    Frame {
        variant: VariantId,
        revision: Revision,
        shown: Shown,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        late_by_us: Option<u64>,
    },
    ClientJoined {
        name: String,
    },
    ClientLeft,
    /// Права получателя изменились: старые больше не действуют.
    RightsChanged {
        grants: Vec<Grant>,
    },
    Refused {
        refusal: Refusal,
    },
    Diagnostic {
        reading: Value,
    },
}

impl EventBody {
    pub const fn topic(&self) -> Topic {
        match self {
            Self::Edited { .. }
            | Self::Undone { .. }
            | Self::VariantsChanged
            | Self::Saved { .. } => Topic::Document,
            Self::Job { .. } => Topic::Jobs,
            Self::Playback { .. } => Topic::Playback,
            Self::Frame { .. } => Topic::Frames,
            Self::ClientJoined { .. }
            | Self::ClientLeft
            | Self::RightsChanged { .. }
            | Self::Refused { .. } => Topic::Clients,
            Self::Diagnostic { .. } => Topic::Diagnostics,
        }
    }

    /// Можно ли выбросить событие, когда клиент не успевает. Важное не прореживают: вместо него приходит разрыв.
    pub const fn can_be_thinned(&self) -> bool {
        match self {
            Self::Playback { .. } | Self::Frame { .. } | Self::Diagnostic { .. } => true,
            Self::Job { job } => !job.state.is_over(),
            _ => false,
        }
    }
}
