//! Отчёт до записи: состав, цена и выбор человека. На диск он ложится, только когда его попросили сохранить.
use super::{
    desk::ReportRefusal,
    evidence,
    evidence::Report,
    inputs::Patience,
    papers::Papers,
    taken_from::{TakenFrom, taken_from},
    words,
};
use recorder::{
    Cancel, Choice, Draft, DraftError, ExportError, Exported, FlightRecorder, Folders, FragmentId,
    Item, ItemId, Limit, Missing, Sensitivity, Total,
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// Черновик отчёта об одном происшествии. Состав неизменен: запись в журнал и правки проекта идут дальше без него.
pub struct ReportDraft {
    incident: FragmentId,
    draft: Draft,
    report: Arc<Report>,
    /// Откуда снят каждый захваченный кусок. Ищут это один раз, пока отчёт готовят в фоне: проект бывает большим.
    taken: BTreeMap<ItemId, TakenFrom>,
}

impl ReportDraft {
    /// Собирает всё, что можно отдать, и отмечает то, что разрешили настройки. Читает входные файлы: зовут в фоне. `story` —
    /// рассказ о беде для человека.
    pub(super) fn prepare(
        (flight, papers): (&FlightRecorder, &Papers),
        incident: FragmentId,
        story: String,
        cancel: &Cancel,
    ) -> Result<Self, ReportRefusal> {
        let case = papers.of(incident);
        let case = case.unwrap_or_else(evidence::without_papers);
        let patience = Patience {
            within: flight.settings().package.wait_for_files,
            cancel: cancel.clone(),
        };
        let report = Arc::new(Report::of(&case, story, &patience));
        let draft = flight.draft(incident, report.clone());
        let draft = draft.map_err(|error| match error {
            DraftError::Fragment(why) => ReportRefusal::Unavailable(why),
            error => ReportRefusal::Failed(error.to_string()),
        })?;
        let taken = draft.items().filter_map(|item| {
            let note = draft.captured(item.id)?;
            Some((item.id, taken_from(note, &case)?))
        });
        Ok(Self {
            incident,
            taken: taken.collect(),
            draft,
            report,
        })
    }

    pub const fn incident(&self) -> FragmentId {
        self.incident
    }

    /// Весь состав: и то, что войдёт, и то, что выключено.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.draft.items()
    }

    /// Откуда снят этот кусок, словами проекта. `None` — он не снят или проекта не было. В отчёт это не идёт.
    pub fn taken_from(&self, item: ItemId) -> Option<&TakenFrom> {
        self.taken.get(&item)
    }

    /// Решает судьбу одного куска. `false` — такого нет.
    pub fn choose(&mut self, item: ItemId, choice: Choice) -> bool {
        self.draft.set_included(item, choice)
    }

    /// Выключает всё, в чём видно человека или его работу. Программе такое в отчёт класть не дают.
    pub fn leave_out_the_personal(&mut self) {
        let is_personal = |own: &&Sensitivity| words::is_personal(**own);
        for own in Sensitivity::ALL.iter().filter(is_personal) {
            self.draft.exclude_every(*own);
        }
    }

    pub fn total(&self) -> Total {
        self.draft.total()
    }

    /// Больше отчёт не бывает.
    pub fn limit_bytes(&self) -> u64 {
        self.draft.limit_bytes()
    }

    /// Чего в отчёте не будет, что ни выбери.
    pub fn missing(&self) -> &[Missing] {
        self.draft.missing()
    }

    /// Чего по нынешнему выбору сказать нельзя.
    pub fn limits(&self) -> Vec<Limit> {
        self.draft.limits()
    }

    /// Пишет выбранное в новую папку. Прежнего там не затирает.
    pub(crate) fn save(&self, target: &Path, cancel: &Cancel) -> Result<Exported, ReportRefusal> {
        self.report.close(self.draft.limits());
        let saved = self.draft.export(target, &Folders, cancel);
        saved.map_err(|error| match error {
            ExportError::TargetIsTaken => ReportRefusal::TargetIsTaken,
            ExportError::OverLimit { limit_bytes } => ReportRefusal::TooLarge { limit_bytes },
            error => ReportRefusal::Failed(error.to_string()),
        })
    }
}

impl std::fmt::Debug for ReportDraft {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "ReportDraft({}, {:?})", self.incident.0, self.total())
    }
}
