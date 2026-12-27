//! События. Поток один и пронумерован; клиент видит те, на которые подписан и имеет право.
use crate::{
    ClientId, ClientKind, ClientName, Decision, EventNumber, Grant, Job, OperationId, ProjectId,
    Question, QuestionId, Refusal, Revision, Shown, Touched, VariantId,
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
        /// Операция, которую обратили: у отмены это правка, у повтора — сама отмена.
        undone: OperationId,
        touched: Vec<Touched>,
    },
    VariantsChanged,
    /// Эта версия лежит в файле. Следующие могли и не попасть: о них скажет [`Unsaved`](Self::Unsaved).
    Saved {
        variant: VariantId,
        revision: Revision,
        /// Личность проекта. Записали его отдельной копией — у копии она своя.
        project: ProjectId,
    },
    /// В документе появилось то, чего в файле нет.
    Unsaved {
        variant: VariantId,
        revision: Revision,
    },
    /// Ответов служб, которых не хватило операции, дождались: её можно прислать ещё раз. Приходит тому, кто её прислал, и
    /// может обогнать сам отказ: ответы пришли, пока его составляли.
    AnswersReady {
        to: ClientId,
        waited: OperationId,
    },
    Job {
        job: Box<Job>,
    },
    /// Идёт ли показ, откуда и с какой скоростью. Названий и путей в `state` не кладут: событие видят и без права на
    /// содержимое.
    Playback {
        variant: VariantId,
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
        name: ClientName,
        kind: ClientKind,
    },
    ClientLeft,
    /// Права клиента изменились: старые больше не действуют. Видят это он сам и владелец. Скрытое раньше ядро не
    /// досылает: если стало можно больше, состояние надо перечитать. Здесь только действующие выдачи: закончился срок
    /// одной из них — событие приходит снова.
    RightsChanged {
        of: ClientId,
        grants: Vec<Grant>,
    },
    /// Владельца просят решить. Ответа ждут не дольше срока, названного в вопросе.
    Asked {
        question: Box<Question>,
    },
    /// Вопрос закрыт. Владелец промолчал или клиент ушёл — это тоже запрет.
    Answered {
        question: QuestionId,
        /// Кому отвечали.
        to: ClientId,
        decision: Decision,
        /// Сколько действует ответ. `None` — владелец не отвечал, спрашивать можно снова.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_in_ms: Option<u64>,
    },
    /// Данное владельцем разрешение закончилось. Поток событий, который на нём держался, закрыт: чего клиент с тех
    /// пор не видит, ему не дошлют, и копию состояния надо считать устаревшей.
    AnswerEnded {
        question: QuestionId,
        to: ClientId,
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
            | Self::Saved { .. }
            | Self::Unsaved { .. }
            | Self::AnswersReady { .. } => Topic::Document,
            Self::Job { .. } => Topic::Jobs,
            Self::Playback { .. } => Topic::Playback,
            Self::Frame { .. } => Topic::Frames,
            Self::ClientJoined { .. }
            | Self::ClientLeft
            | Self::RightsChanged { .. }
            | Self::Asked { .. }
            | Self::Answered { .. }
            | Self::AnswerEnded { .. }
            | Self::Refused { .. } => Topic::Clients,
            Self::Diagnostic { .. } => Topic::Diagnostics,
        }
    }

    /// Можно ли выбросить событие, когда клиент не успевает. Важное не прореживают: вместо него приходит разрыв. Из
    /// состояний показа и работы выбрасывают только те, после которых есть новые.
    pub const fn can_be_thinned(&self) -> bool {
        match self {
            Self::Playback { .. } | Self::Frame { .. } | Self::Diagnostic { .. } => true,
            Self::Job { job } => !job.state.is_over(),
            _ => false,
        }
    }
}
