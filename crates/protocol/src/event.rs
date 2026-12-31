//! События. Поток один и пронумерован; клиент видит те, на которые подписан и имеет право.
use crate::{
    ClientId, ClientKind, ClientName, Decision, EventNumber, GestureId, Grant, Job, JobId,
    OperationId, ProjectId, Question, QuestionId, Refusal, Revision, ShelfItem, ShelfName, Shown,
    Touched, VariantChange, VariantId, window::WindowPart,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Topic {
    /// Подтверждённые правки, варианты, сохранение.
    Document,
    Jobs,
    /// Показ и окно редактора: что в нём открыто, выбрано и играет.
    Playback,
    Frames,
    Clients,
    Diagnostics,
    /// Настройки программы.
    Settings,
    /// Личные полки человека.
    Shelves,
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
        /// Из какой ветки эту работу приняли. `None` — её сделали здесь.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_variant: Option<VariantId>,
    },
    /// Правку сняли или вернули. Это новая версия, а не возврат номера.
    Undone {
        variant: VariantId,
        revision: Revision,
        /// Операция, которую обратили: у отмены это правка, у повтора — сама отмена.
        undone: OperationId,
        touched: Vec<Touched>,
    },
    /// Отменили работу, не спрашивая её автора: он узнаёт об этом отсюда.
    Reverted {
        variant: VariantId,
        revision: Revision,
        /// Чья она была. `None` — того клиента ядро уже не помнит.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<ClientId>,
        /// От последней к первой.
        undone: Vec<OperationId>,
        touched: Vec<Touched>,
    },
    /// Список веток стал другим. Как ветку зовут, говорит чтение `variant.list`: право на названия сверяют там.
    VariantsChanged {
        variant: VariantId,
        change: VariantChange,
    },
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
    /// В файл проекта сейчас не записать, и вот почему: причина — имя из общего словаря. Работа при этом цела и остаётся в
    /// памяти. `None` — беда прошла.
    FileTrouble {
        variant: VariantId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Жест снят не его хозяином: другой убрал то, что тот правил, или упал расчёт. Приходит хозяину; дальше он правит
    /// заново, другим жестом.
    GestureLost {
        to: ClientId,
        gesture: GestureId,
        refusal: Arc<Refusal>,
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
    /// Окно редактора стало другим: открыли другое место, выбрали, пустили, взялись за правку. Кто это сделал, говорит `client`:
    /// окно или программа, чью просьбу оно исполнило. Здесь только то, что не выдаёт названий, остальное читают через
    /// `window.state`. Приходит не чаще заданного, поэтому частые перемены сложены в одну.
    WindowChanged {
        /// Ветка, на которой окно открыто.
        variant: VariantId,
        /// Число из снимка. Между событиями оно растёт и больше чем на единицу.
        version: u64,
        /// Что стало другим с прошлого события.
        changed: Vec<WindowPart>,
        /// Где плейхед. Пока показ идёт, об одном его ходе рассказывают через равные промежутки.
        at: String,
        is_playing: bool,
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
    /// Тот же проект записан отдельной копией, и личность у него теперь такая. Документ, версии и ветки прежние: читать заново
    /// нечего. Приходит всем: по личности после перезапуска редактора видно, тот ли проект открыт.
    ProjectRenamed {
        project: ProjectId,
    },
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
        refusal: Arc<Refusal>,
    },
    /// Клиент сделал что-то вне документа: сохранил, вывел, открыл. Видят это он сам и владелец. Что именно вышло, сказано
    /// в ответе на просьбу: там бывают пути и названия.
    Acted {
        action: String,
        /// Личная полка, которую просьба назвала. Что на ней стало с вещами, скажет `shelf_changed`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shelf: Option<ShelfName>,
        /// Работа, которую действие завело. Нескольких сразу здесь нет: их назвал ответ, а в событиях они узнаются по операции.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job: Option<JobId>,
    },
    Diagnostic {
        reading: Value,
    },
    /// Настройки программы стали другими, кто бы их ни сменил: владелец, чужая программа или файл. Здесь только имена, каждое
    /// из чтения `settings.list`: сами значения читают через `settings.get`, и права сверят там. О закрытых настройках событие
    /// молчит.
    SettingsChanged {
        /// Растёт с каждой переменой и считается с запуска программы.
        version: u64,
        names: Vec<String>,
    },
    /// На личной полке человека что-то появилось, сменилось или пропало, кто бы это ни сделал: владелец, чужая программа, соседний
    /// редактор или рука в папке. Самих вещей здесь нет: их читают через `shelf.get`.
    ShelfChanged {
        /// Растёт с каждой переменой на любой из полок и считается с запуска программы.
        version: u64,
        shelf: ShelfName,
        /// Затронутые вещи, в том числе пропавшие. `None` — их слишком много: полку перечитывают целиком.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        items: Option<Vec<ShelfItem>>,
    },
}

impl EventBody {
    pub const fn topic(&self) -> Topic {
        match self {
            Self::Edited { .. }
            | Self::Undone { .. }
            | Self::Reverted { .. }
            | Self::VariantsChanged { .. }
            | Self::Saved { .. }
            | Self::Unsaved { .. }
            | Self::FileTrouble { .. }
            | Self::GestureLost { .. }
            | Self::AnswersReady { .. } => Topic::Document,
            Self::Job { .. } => Topic::Jobs,
            Self::Playback { .. } | Self::WindowChanged { .. } => Topic::Playback,
            Self::Frame { .. } => Topic::Frames,
            Self::ClientJoined { .. }
            | Self::ClientLeft
            | Self::ProjectRenamed { .. }
            | Self::RightsChanged { .. }
            | Self::Asked { .. }
            | Self::Answered { .. }
            | Self::AnswerEnded { .. }
            | Self::Refused { .. }
            | Self::Acted { .. } => Topic::Clients,
            Self::Diagnostic { .. } => Topic::Diagnostics,
            Self::SettingsChanged { .. } => Topic::Settings,
            Self::ShelfChanged { .. } => Topic::Shelves,
        }
    }

    /// Можно ли выбросить событие, когда клиент не успевает. Важное не прореживают: вместо него приходит разрыв. Из
    /// состояний показа и работы выбрасывают только те, после которых есть новые.
    pub const fn can_be_thinned(&self) -> bool {
        match self {
            Self::Playback { .. }
            | Self::WindowChanged { .. }
            | Self::Frame { .. }
            | Self::Diagnostic { .. } => true,
            Self::Job { job } => !job.state.is_over(),
            _ => false,
        }
    }
}
