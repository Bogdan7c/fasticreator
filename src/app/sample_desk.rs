//! Владелец образцового кадра: берёт его, показывает рядом с текущим и подгоняет под него цвет.
//!
//! Образец — это снимок кадра, каким он был на экране, и цвет самого клипа несколькими числами: без слоёв коррекции над ним, иначе общий слой над обоими клипами сработал бы дважды —
//! сначала внутри подгонки, потом сам. Снимок остаётся в видеопамяти и нужен шторке. Подгоняют по числам, и делает это служба [`color.match`](crate::session::services::objects::matching):
//! того плана к этому времени может уже не быть.
use super::{EditorApp, frame_looks::LookPurpose, presentation::PresentedFrame};
use crate::{
    editor::color_match::Portrait,
    gpu_textures::{GpuSession, GpuTextures, NativeTexture},
    model::{
        ids::ClipId,
        project::{Clip, Project},
        time::Time,
    },
    session::{
        services::objects::matching::{self, MATCH, MatchInput, is_shot},
        works::{Former, Pursuit, Ticket},
    },
    state::{
        client_view::Seat,
        compare::{Against, CompareWish, CompareWork, ShownCompare},
        last_choice::ChoiceTurn,
    },
    ui::notices,
};
use kernel::{ProjectTurn, reasons};
use media_engine::{
    error::Result,
    scopes::{Pending, ScopePainter, Tones},
};
use protocol::{JobState, Refusal, RefusalCode, Value};
use std::sync::Arc;

const NO_SAMPLE: &str = "Take a sample frame first.";

struct Sample {
    /// Отличает этот образец от прежнего.
    number: u64,
    shown: NativeTexture,
    seen: gpu::Texture,
    /// Цвет самого клипа, без слоёв над ним. `None` — сравнивать не с чем: кадр чёрный.
    portrait: Option<Portrait>,
    name: String,
}

/// Что начато.
enum Work {
    /// Ждёт картинку клипа, чтобы взять её за образец.
    Taking(Shot),
    /// Образец взят, а его цвет видеокарта ещё считает.
    Measuring(Box<(Sample, Pending<Tones>)>),
    /// Подгоняет служба.
    Matching(Matching),
}

/// Клип, с которого снимают образец.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shot {
    pub(super) clip: ClipId,
    /// Каким был номер кадра, когда о клипе спросили: более старые кадры его не показывают.
    asked_on: u64,
}

struct Matching {
    clip: ClipId,
    /// Откуда смотрели, когда нажали кнопку.
    seen_from: Seat,
    project: ProjectTurn,
    /// На каком ходу выбора просили.
    asked: ChoiceTurn,
    work: Ticket,
}

#[derive(Default)]
pub(super) struct SampleDesk {
    /// Нет только в проверках без видеокарты.
    worker: Option<Worker>,
    sample: Option<Sample>,
    work: Option<Work>,
    /// Сколько образцов взяли.
    taken: u64,
    /// Кадр «до правки», который сейчас слева от шторки.
    before: Option<(u64, NativeTexture)>,
}

struct Worker {
    painter: ScopePainter,
    textures: Arc<GpuTextures>,
}

impl SampleDesk {
    pub(super) fn on_gpu(session: &GpuSession) -> Self {
        Self {
            worker: Some(Worker {
                painter: ScopePainter::new(session.gpu.clone()),
                textures: session.textures.clone(),
            }),
            ..Self::default()
        }
    }

    /// Клип, картинку которого ждут от проигрывателя.
    pub(super) const fn awaited(&self) -> Option<Shot> {
        match &self.work {
            Some(Work::Taking(shot)) => Some(*shot),
            Some(Work::Measuring(_) | Work::Matching(_)) | None => None,
        }
    }

    /// Образец для приборов: номер и картинка.
    pub(super) fn sample(&self) -> Option<(u64, &gpu::Texture)> {
        self.sample.as_ref().map(|it| (it.number, &it.seen))
    }

    /// Прежний проект закрыт.
    pub(super) fn forget_project(&mut self) {
        self.sample = None;
        self.work = None;
        self.before = None;
    }

    const fn doing(&self) -> CompareWork {
        match self.work {
            None => CompareWork::Idle,
            Some(Work::Taking(_) | Work::Measuring(_)) => CompareWork::Taking,
            Some(Work::Matching(_)) => CompareWork::Matching,
        }
    }

    /// Двигает дальше образец, который берут. Подгонку двигает не окно.
    fn follow_taking(
        &mut self,
        frame: Option<&PresentedFrame>,
        name_of: impl Fn(ClipId) -> String,
    ) -> Result<()> {
        let Some(worker) = &mut self.worker else {
            self.work = None;
            return Ok(());
        };
        match self.work.take() {
            Some(Work::Taking(shot)) => {
                let frame = frame.filter(|frame| frame.number() > shot.asked_on);
                let picture = frame.and_then(|frame| {
                    let own = frame.view(LookPurpose::ShotItself.tag())?;
                    Some((frame.source()?, own))
                });
                self.work = Some(match picture {
                    None => Work::Taking(shot),
                    Some((seen, own)) => {
                        self.taken += 1;
                        let sample = Sample {
                            number: self.taken,
                            shown: worker.textures.register(seen),
                            seen: seen.clone(),
                            portrait: None,
                            name: name_of(shot.clip),
                        };
                        Work::Measuring(Box::new((sample, worker.painter.tones(own)?)))
                    }
                });
            }
            Some(Work::Measuring(taken)) => match taken.1.poll()? {
                None => self.work = Some(Work::Measuring(taken)),
                Some(tones) => {
                    let portrait = Portrait::of(&tones);
                    self.sample = Some(Sample {
                        portrait,
                        ..taken.0
                    });
                }
            },
            other => self.work = other,
        }
        Ok(())
    }

    /// Картинка слева от шторки.
    fn left(
        &mut self,
        against: Against,
        frame: Option<&PresentedFrame>,
    ) -> Option<egui::TextureId> {
        if against == Against::Sample {
            self.before = None;
            return self.sample.as_ref().map(|it| it.shown.sized().id);
        }
        let worker = self.worker.as_ref()?;
        let frame = frame?;
        // Править ещё нечего: до правки кадр тот же.
        let picture = frame.view(LookPurpose::Compared.tag()).or(frame.source())?;
        if self.before.as_ref().is_none_or(|it| it.0 != frame.number()) {
            self.before = Some((frame.number(), worker.textures.register(picture)));
        }
        self.before.as_ref().map(|(_, texture)| texture.sized().id)
    }
}

/// Верхний клип с картинкой в этот момент: он и есть «этот план». Титры и слои коррекции лежат
/// поверх плана, но сами планом не бывают.
fn shot_at(document: &Project, at: Time) -> Option<&Clip> {
    let tracks = document.tracks().iter().filter(|track| track.visible());
    let mut clips = tracks.flat_map(|track| track.clips());
    clips.find(|clip| is_shot(clip) && clip.start() <= at && at < clip.end())
}

impl EditorApp {
    /// Отдаёт то, что нажали в сравнении, а закрытому сравнению — кончает начатое.
    pub(super) fn send_compare_wish(&mut self) {
        if !self.state.compare.is_open {
            if let Some(Work::Matching(own)) = self.samples.work.take() {
                self.controller.stop_work(&own.work);
            }
            self.samples.before = None;
            self.state.compare.wish = None;
            self.state.compare.shown.left = None;
            return;
        }
        if let Some(wish) = self.state.compare.wish.take() {
            self.start_compare_work(wish);
        }
    }

    /// Раз в кадр: двигает взятие образца и готовит картинку для шторки.
    pub(super) fn follow_compare(&mut self, context: &egui::Context) {
        if !self.state.compare.is_open {
            return;
        }
        let document = self.controller.document();
        let name_of = |clip| {
            let clip = document.clip(clip);
            clip.map_or_else(String::new, |clip| clip.name().to_owned())
        };
        let sample = |desk: &SampleDesk| desk.sample.as_ref().map(|it| it.number);
        let former = sample(&self.samples);
        let followed = self.samples.follow_taking(self.frames.current(), name_of);
        if let Err(error) = followed {
            self.state.notify(notices::engine_error_text(&error));
        }
        if sample(&self.samples) != former {
            self.state.compare.against = Against::Sample;
        }
        self.follow_matching();
        let view = &mut self.state.compare;
        if view.against == Against::Sample && self.samples.sample.is_none() {
            view.against = Against::Before;
        }
        view.shown = ShownCompare {
            left: self.samples.left(view.against, self.frames.current()),
            sample: self.samples.sample.as_ref().map(|it| it.name.clone()),
            work: self.samples.doing(),
        };
        if view.shown.work != CompareWork::Idle {
            context.request_repaint();
        }
    }

    fn start_compare_work(&mut self, wish: CompareWish) {
        let no_shot = Refusal::new(RefusalCode::NotAllowedHere).because(reasons::COLOR_NO_SHOT);
        let no_shot = self.controller.refusal_text(&no_shot);
        let Some(frame) = self.frames.current() else {
            self.state.notify(no_shot);
            return;
        };
        let (at, asked_on) = (frame.at(), frame.number());
        let document = self.controller.document();
        match wish {
            CompareWish::TakeSample => match shot_at(document, at).map(Clip::id) {
                Some(clip) => self.samples.work = Some(Work::Taking(Shot { clip, asked_on })),
                None => self.state.notify(no_shot),
            },
            CompareWish::Match => {
                let Some(sample) = &self.samples.sample else {
                    self.state.notify(NO_SAMPLE);
                    return;
                };
                let Some(sample) = sample.portrait else {
                    let empty = Refusal::new(RefusalCode::NotAllowedHere);
                    let empty = empty.because(reasons::COLOR_NOTHING_TO_MATCH);
                    self.state.notify(self.controller.refusal_text(&empty));
                    return;
                };
                // Подгоняют выбранный клип, а если его в кадре нет — тот, что виден.
                let selected = document.sole_subject(self.state.selection().clips());
                let selected =
                    selected.filter(|clip| is_shot(clip) && clip.start() <= at && at < clip.end());
                let clip = selected.or_else(|| shot_at(document, at)).map(Clip::id);
                match clip {
                    Some(clip) => self.order_match((clip, at), sample, self.turn_of_request()),
                    None => self.state.notify(no_shot),
                }
            }
        }
    }

    fn order_match(&mut self, (clip, at): (ClipId, Time), sample: Portrait, asked: ChoiceTurn) {
        let seen_from = self.controller.seat();
        let Seat { variant, place } = seen_from;
        let input = MatchInput::of((variant, place), (clip, at), &sample);
        // Поправят что-то в монтаже, пока считают, — подгонки человек всё равно ждёт.
        let former = Former::Unnamed;
        let pursuit = Pursuit { variant, former };
        self.samples.work = Some(Work::Matching(Matching {
            clip,
            seen_from,
            project: self.controller.project_turn(),
            asked,
            work: self.controller.pursue(MATCH, &input, pursuit),
        }));
    }

    /// Смотрит, чем кончилась подгонка. Правит документ сама служба, а окно открывает поставленную коррекцию.
    fn follow_matching(&mut self) {
        let own = match self.samples.work.take() {
            Some(Work::Matching(own)) if own.project == self.controller.project_turn() => own,
            Some(Work::Matching(_)) => return,
            other => {
                self.samples.work = other;
                return;
            }
        };
        match self.controller.work_state(&own.work) {
            JobState::Done { result } => self.show_match(&own, result.as_ref()),
            JobState::Failed { refusal } => {
                // Клипа или его ветки больше нет: человек убрал их сам, и говорить ему об этом незачем.
                let document = self.controller.read_near(own.seen_from);
                if document.is_ok_and(|document| document.clip(own.clip).is_some()) {
                    self.state.notify(self.controller.refusal_text(&refusal));
                }
            }
            JobState::Cancelled | JobState::Outdated => {}
            _ => self.samples.work = Some(Work::Matching(own)),
        }
    }

    fn show_match(&mut self, own: &Matching, told: Option<&Value>) {
        self.follow_others();
        let Some(effect) = told.and_then(matching::matched) else {
            return;
        };
        // Смотреть могли уйти в другую ветку, а поставленное — сразу отменить.
        let clip = own.clip;
        let placed = self.controller.document().clip(clip);
        let is_here = own.seen_from.variant == self.controller.variant()
            && placed.is_some_and(|clip| clip.effects().instance(effect).is_some());
        if !is_here {
            return;
        }
        self.answering(own.asked, |app| {
            // Пока считали, могли выбрать другое: тогда коррекция ложится молча.
            if !app.answers_late() {
                app.reveal_placed(clip, effect);
            }
        });
    }
}

#[cfg(test)]
#[path = "sample_desk_tests.rs"]
pub(in crate::app) mod tests;
