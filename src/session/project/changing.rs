//! Смена проекта по просьбе чужой программы: открыть другой или начать новый.
//!
//! О несохранённом судит тот же [`judge`], что и для человека, а ответ программа даёт сразу, входом действия: спрашивать её по ходу дела некому.
use super::{
    NotKept, ProjectActions, Unsaved, Work, busy,
    described::{NewInput, OpenInput, Source, why_not_kept, why_not_read},
    desk::{Verdict, blank, judge},
    home::Next,
    not_here, project_replaced, real,
};
use crate::{editor::AutosaveScope, terminal::say};
use kernel::{Acted, Asked, Host, Parting, ProjectTurn, reasons};
use protocol::{Refusal, RefusalCode};
use std::path::{Path, PathBuf};

/// Что станет с работой, которой нет в файле.
enum WayOut {
    /// Терять нечего, или потерять её согласились.
    Losing(Parting),
    /// Она ляжет копией рядом.
    KeepingACopy,
}

impl ProjectActions {
    pub(super) fn open(&self, asked: &Asked, input: &OpenInput) -> Result<Acted, Refusal> {
        let path = match input.source()? {
            Source::File(path) => real(asked, path)?.to_owned(),
            Source::NewestCopy => self.newest_allowed_copy(asked)?,
        };
        // Записывают раньше, чем читают: открыть могли попросить и этот же файл, и прочитанное до записи было бы уже вчерашним.
        let way = self.way_out(asked, input.unsaved.with(input.work))?;
        let file = self.home.read(path).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ);
            refusal.with("why", why_not_read(&error))
        })?;
        self.replace(asked, way, Next::File(Box::new(file)))
    }

    pub(super) fn start_new(&self, asked: &Asked, input: &NewInput) -> Result<Acted, Refusal> {
        let way = self.way_out(asked, input.unsaved.with(input.work))?;
        self.replace(asked, way, Next::New(Box::new(blank())))
    }

    /// Самая свежая из оставшихся копий, о которых человеку ещё не сказали.
    pub(super) fn newest_copy(&self) -> Result<String, Refusal> {
        let copies = self.home.left_over().copies.into_iter();
        // Имени, которого не записать текстом, не назвать и праву.
        let mut named = copies.filter_map(|copy| copy.into_os_string().into_string().ok());
        named.next().ok_or_else(no_kept_copy)
    }

    /// Она же, но только если на неё и давали право: пока его сверяли, рядом могла лечь ещё одна.
    fn newest_allowed_copy(&self, asked: &Asked) -> Result<PathBuf, Refusal> {
        let copies = self.home.left_over().copies;
        let mut allowed = copies
            .iter()
            .filter_map(|copy| asked.real(copy.to_str()?))
            .map(|copy| copy.as_path().to_owned());
        allowed.next().ok_or_else(no_kept_copy)
    }

    /// Чем программа расплатится за смену проекта. Отказывают раньше, чем станут зря читать файл, а последнее слово всё равно у самой замены.
    ///
    /// Согласие — на работу той версии, которую программа видела и назвала: о следующей правке она ещё не знает, сколько бы раз
    /// просьбу ни повторяли.
    fn way_out(&self, asked: &Asked, unsaved: Unsaved) -> Result<WayOut, Refusal> {
        let host = self.host()?;
        let now = host.work_version();
        let nothing = Parting::losing_nothing(asked.project);
        match judge(host.file_state().into(), now, unsaved) {
            Verdict::NothingToLose => {
                self.keep_the_count(&host);
                Ok(WayOut::Losing(nothing))
            }
            Verdict::Agreed => Ok(WayOut::Losing(Parting::losing(asked.project, now))),
            // Мгновение, и терять будет нечего.
            Verdict::Wait => Err(busy()),
            // Не записалось — отвечают так же, как на `project.save`, и открыт прежний проект.
            Verdict::SaveFirst => self.save(asked).map(|_| WayOut::Losing(nothing)),
            Verdict::SetAside => Ok(WayOut::KeepingACopy),
            Verdict::Ask => {
                let field = match unsaved {
                    Unsaved::Discard(_) => "work",
                    Unsaved::Refuse | Unsaved::Save | Unsaved::KeepCopy => "unsaved",
                };
                let refusal = not_here(reasons::PROJECT_UNSAVED).in_field(field);
                Err(refusal.with("work", now.0))
            }
        }
    }

    /// Терять нечего, но счёт выданных номеров в файле мог и отстать: номер отменённого объекта другой клиент уже видел, и достаться новому он
    /// не должен. Так же расстаётся с проектом и окно.
    fn keep_the_count(&self, host: &Host) {
        let counting = self.home.begin_autosave(host, AutosaveScope::Counter);
        let kept = counting.map(|saving| saving.carry_out(host, self.home.writer()));
        // Записи счёта никто не просил, и держать из-за неё проект нельзя: содержимое в файле прежнее.
        if let Some(Err(why)) = kept {
            say(format_args!(
                "The counter of numbers was not written: {why:?}"
            ));
        }
    }

    /// Меняет проект. Порядок один: сперва копия, потом замена, и расстаются ровно с тем, что в копию попало. Не сменился — копия
    /// остаётся при проекте: её приберут, когда работа ляжет в свой файл, а повторная просьба положит свою туда же.
    fn replace(&self, asked: &Asked, way: WayOut, next: Next) -> Result<Acted, Refusal> {
        let (parting, kept) = match way {
            WayOut::Losing(parting) => (parting, None),
            WayOut::KeepingACopy => {
                let work = Work::of(&self.host()?, &self.home);
                if work.turn != asked.project {
                    return Err(project_replaced());
                }
                let (parting, copy) = self.home.put_aside(work);
                (parting, Some(copy.map_err(|why| not_kept(&why))?))
            }
        };
        if let Err(refusal) = self.replaces.replace(next, parting) {
            if let Some(copy) = kept {
                self.home.is_kept_in(copy, parting.project);
            }
            return Err(refusal);
        }
        let kept = kept.as_ref().map(super::KeptCopy::path);
        if let Some(copy) = kept {
            self.replaces.tell_kept(copy);
        }
        self.opened_instead_of(asked.project, kept)
    }

    /// Ответ о смене, которую просил клиент. Её номер берут не из «нынешнего события»: пока ответ составляют, человек мог
    /// открыть третий проект, и клиент принял бы его за свой. Замена удалась — значит, проект `former` сменила именно она.
    fn opened_instead_of(
        &self,
        former: ProjectTurn,
        kept: Option<&Path>,
    ) -> Result<Acted, Refusal> {
        let opened = self.host()?.replaced_with(former);
        let output = opened.and_then(|mut opened| {
            opened.kept_copy = kept.map(|copy| copy.display().to_string());
            serde_json::to_value(opened).ok()
        });
        let unknown = || Refusal::new(RefusalCode::OutcomeUnknown);
        output.map(Acted::Done).ok_or_else(unknown)
    }
}

fn no_kept_copy() -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotFound).because(reasons::PROJECT_NO_KEPT_COPY);
    refusal.in_field("copy")
}

/// Копия не легла, и расставаться с работой нельзя: проект прежний.
fn not_kept(why: &NotKept) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN);
    refusal.in_field("unsaved").with("why", why_not_kept(why))
}
