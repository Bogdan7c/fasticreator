//! Смена проекта по просьбе чужой программы: открыть другой или начать новый.
//!
//! О несохранённом судит тот же [`judge`], что и для человека, а ответ программа даёт сразу, входом действия: спрашивать её по ходу дела некому.
use super::{
    Leaving, LeftCopy, NotKept, ProjectActions, Unsaved, Wanted, Work, busy,
    described::{NewInput, OpenInput, Source, why_not_kept, why_not_read},
    desk::{Verdict, blank, judge},
    has_nothing_to_lose,
    home::Next,
    not_here, project_replaced, real,
};
use crate::{editor::AutosaveScope, project_file::LoadError, terminal::say};
use kernel::{Acted, Asked, Host, Parting, ProjectTurn, reasons};
use protocol::{ProjectOpened, Refusal, RefusalCode};
use std::{
    path::Path,
    sync::mpsc::{RecvTimeoutError, channel},
};

/// Что станет с работой, которой нет в файле.
enum WayOut {
    /// Терять нечего, или потерять её согласились.
    Losing(Parting),
    /// Она ляжет копией рядом.
    KeepingACopy,
}

impl ProjectActions {
    pub(super) fn open(&self, asked: &Asked, input: &OpenInput) -> Result<Acted, Refusal> {
        let (wanted, silent) = match input.source()? {
            Source::File(path) => (Wanted::from(real(asked, path)?.to_owned()), 0),
            Source::NewestCopy => {
                let (copy, silent) = self.newest_allowed_copy(asked)?;
                (copy.into(), silent)
            }
        };
        // Записывают раньше, чем читают: открыть могли попросить и этот же файл, и прочитанное до записи было бы уже вчерашним.
        let way = self.way_out(asked, input.unsaved.with(input.work))?;
        let file = self.home.read(wanted).map_err(|why| not_read(&why))?;
        let (opened, kept) = self.replace(asked, way, Next::File(Box::new(file)))?;
        told(ProjectOpened {
            silent_places: u32::try_from(silent).ok().filter(|silent| *silent > 0),
            kept_copy: kept,
            ..opened
        })
    }

    pub(super) fn start_new(&self, asked: &Asked, input: &NewInput) -> Result<Acted, Refusal> {
        let way = self.way_out(asked, input.unsaved.with(input.work))?;
        let (opened, kept_copy) = self.replace(asked, way, Next::New(Box::new(blank())))?;
        told(ProjectOpened {
            kept_copy,
            ..opened
        })
    }

    /// Самая свежая из оставшихся копий, о которых человеку ещё не сказали.
    pub(super) fn newest_copy(&self) -> Result<String, Refusal> {
        let (found, silent) = self.home.left_over();
        // Имени, которого не записать текстом, не назвать и праву.
        let paths = found.copies.into_iter().map(|found| found.copy.path);
        let mut named = paths.filter_map(|path| path.into_os_string().into_string().ok());
        named.next().ok_or_else(|| no_kept_copy(silent))
    }

    /// Она же, но только если на неё и давали право: пока его сверяли, рядом могла лечь ещё одна. Помнит и то, что в ней лежит: до самого чтения
    /// ещё пишут нынешний проект, и под её именем успел бы оказаться другой. Второе — сколько мест так и не ответило.
    fn newest_allowed_copy(&self, asked: &Asked) -> Result<(LeftCopy, usize), Refusal> {
        let (found, silent) = self.home.left_over();
        let copies = found.copies.into_iter().map(|found| found.copy);
        let mut allowed = copies.filter_map(|copy| {
            let path = asked.real(copy.path.to_str()?)?.as_path().to_owned();
            Some(LeftCopy { path, ..copy })
        });
        let newest = allowed.next().ok_or_else(|| no_kept_copy(silent))?;
        Ok((newest, silent))
    }

    /// Чем программа расплатится за смену проекта. Отказывают раньше, чем станут зря читать файл, а последнее слово всё равно у самой замены.
    ///
    /// Согласие — на работу той версии, которую программа видела и назвала: о следующей правке она ещё не знает, сколько бы раз
    /// просьбу ни повторяли.
    fn way_out(&self, asked: &Asked, unsaved: Unsaved) -> Result<WayOut, Refusal> {
        let host = self.host()?;
        if has_nothing_to_lose(host.file_state()) {
            // Терять нечего, если работа и правда лежит в файле. Нет её там — о ней спросят, как о любой несохранённой.
            self.home
                .is_in_its_file(&host, asked.project, &|| self.home.places_answer_within());
        }
        let look = || {
            let now = host.work_version();
            (now, judge(host.file_state().into(), now, unsaved))
        };
        let (mut now, mut verdict) = look();
        // Проект пишет себя сам: кончит — терять, скорее всего, будет уже нечего.
        if matches!(verdict, Verdict::Wait) {
            self.home.waits_for_any_write(&host, asked.project);
            (now, verdict) = look();
        }
        let nothing = Parting::losing_nothing(asked.project);
        match verdict {
            Verdict::NothingToLose => {
                self.keep_the_count(&host);
                Ok(WayOut::Losing(nothing))
            }
            Verdict::Agreed => Ok(WayOut::Losing(Parting::losing(asked.project, now))),
            // Диск не отпускает эту запись, или уже началась следующая. Просьбу повторят.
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
        let kept = counting.map(|saving| saving.carry_out_patiently(host, self.home.writer()));
        // Записи счёта никто не просил, и держать из-за неё проект нельзя: содержимое в файле прежнее.
        if let Some(Err(why)) = kept {
            say(format_args!(
                "The counter of numbers was not written: {why:?}"
            ));
        }
    }

    /// Меняет проект. Порядок один: сперва копия, потом замена, и расстаются ровно с тем, что в копию попало. Не сменился — копия
    /// остаётся при проекте вместе с прежними: их приберут, когда работа ляжет в свой файл. Отвечает, что открылось и где лежит отложенное.
    fn replace(
        &self,
        asked: &Asked,
        way: WayOut,
        next: Next,
    ) -> Result<(ProjectOpened, Option<String>), Refusal> {
        let mut leaving = match way {
            WayOut::Losing(parting) => Leaving::from(parting),
            WayOut::KeepingACopy => {
                let work = Work::of(&self.host()?, &self.home);
                if work.turn != asked.project {
                    return Err(project_replaced());
                }
                let aside = self.home.put_aside(work).map_err(|why| not_kept(&why))?;
                Leaving::from(aside)
            }
        };
        let aside = leaving.aside().cloned();
        let kept = leaving.kept_copy().map(Path::to_owned);
        let (tell, told) = channel();
        leaving.is_heard_by(move |kept| {
            // Просивший мог уже уйти.
            let _ = tell.send(kept);
        });
        self.replaces
            .replace(next, leaving)
            .map_err(|refusal| match &kept {
                // Проект прежний, а копия уже лежит: программа узнаёт и о том, и о другом.
                Some(copy) => refusal.with("kept_copy", copy.display().to_string()),
                None => refusal,
            })
            .inspect_err(|_| {
                // Просить и получать отказ можно сколько угодно, а копия у проекта остаётся одна, последняя.
                if let Some(aside) = aside {
                    self.home.stays_with(&aside);
                }
            })?;
        let opened = self.opened_instead_of(asked.project)?;
        if kept.is_none() {
            return Ok((opened, None));
        }
        // Копию сверяют ещё раз, когда проект уже другой: пока его меняли, её могли и стереть. Тогда она теперь в другом месте.
        let told = match told.recv_timeout(self.home.places_answer_within() * 2) {
            Ok(told) => told,
            // Не сказали вовремя или сказать уже некому: копии не видел никто, и обещать её нельзя.
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                Err(NotKept::TooSlow)
            }
        };
        let kept = told.map_err(|why| {
            let unknown = Refusal::new(RefusalCode::OutcomeUnknown);
            unknown.in_field("unsaved").with("why", why_not_kept(&why))
        })?;
        Ok((opened, Some(kept.display().to_string())))
    }

    /// Ответ о смене, которую просил клиент. Её номер берут не из «нынешнего события»: пока ответ составляют, человек мог
    /// открыть третий проект, и клиент принял бы его за свой. Замена удалась — значит, проект `former` сменила именно она.
    fn opened_instead_of(&self, former: ProjectTurn) -> Result<ProjectOpened, Refusal> {
        let opened = self.host()?.replaced_with(former);
        opened.ok_or_else(|| Refusal::new(RefusalCode::OutcomeUnknown))
    }
}

fn told(opened: ProjectOpened) -> Result<Acted, Refusal> {
    let output = serde_json::to_value(opened);
    let unknown = |_| Refusal::new(RefusalCode::OutcomeUnknown);
    output.map(Acted::Done).map_err(unknown)
}

/// `silent` — сколько мест, где она могла бы лежать, так и не ответило: стоит спросить ещё раз.
fn no_kept_copy(silent: usize) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotFound).because(reasons::PROJECT_NO_KEPT_COPY);
    let refusal = refusal.in_field("copy");
    match silent {
        0 => refusal,
        silent => refusal.with("silent_places", silent),
    }
}

fn not_read(why: &LoadError) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ);
    match why {
        // Такое бывает только с копией: файл просят по имени, что бы в нём ни лежало. Повторят — получат ту, что самая свежая теперь.
        LoadError::NotTheChosen { .. } | LoadError::ChosenIsGone { .. } => {
            Refusal::new(RefusalCode::Conflict)
                .because(reasons::FILE_CHANGED_OUTSIDE)
                .in_field("copy")
        }
        why => refusal.with("why", why_not_read(why)),
    }
}

/// Копия не легла, и расставаться с работой нельзя: проект прежний.
fn not_kept(why: &NotKept) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN);
    refusal.in_field("unsaved").with("why", why_not_kept(why))
}
