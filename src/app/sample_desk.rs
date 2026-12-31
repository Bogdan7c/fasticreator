//! Владелец образцового кадра: берёт его, показывает рядом с текущим и подгоняет под него цвет.
//!
//! Образец — это два снимка в видеопамяти. Первый показывают: он такой, каким кадр был на экране.
//! По второму считают: это картинка самого клипа, без слоёв коррекции над ним. Иначе общий слой
//! над обоими клипами сработал бы дважды — сначала внутри подгонки, потом сам.
use super::{EditorApp, frame_looks::LookPurpose, presentation::PresentedFrame};
use crate::{
    editor::{EditorAction, EditorCommand, color_match::matched_knobs},
    gpu_textures::{GpuSession, GpuTextures, NativeTexture},
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement},
        effect_name::EffectName,
        effects::BuiltInEffect,
        ids::{ClipId, EffectId},
        project::{Clip, ClipContent, Project},
        time::Time,
    },
    state::{
        compare::{Against, CompareWish, CompareWork, ShownCompare},
        effect_choice::is_correction,
        last_choice::ChoiceTurn,
    },
    ui::notices,
};
use media_engine::{
    error::Result,
    scopes::{Pending, ScopePainter, Tones},
};
use std::sync::Arc;

/// Имя, по которому подгонка узнаёт свою прежнюю коррекцию.
const MATCH_NAME: &str = "Color match";
const NO_SHOT: &str = "There is no clip with a picture under the playhead.";
const NO_SAMPLE: &str = "Take a sample frame first.";
const NOTHING_TO_MATCH: &str = "One of the frames is empty, there is nothing to match.";

struct Sample {
    /// Отличает этот образец от прежнего.
    number: u64,
    shown: NativeTexture,
    seen: gpu::Texture,
    /// Картинка клипа без слоёв над ним.
    own: gpu::Texture,
    name: String,
}

/// Что начато и ждёт видеокарту.
enum Work {
    /// Ждёт картинку клипа, чтобы взять её за образец.
    Taking(Shot),
    /// Ждёт картинку клипа, который подгоняют.
    Looking(Shot),
    Counting {
        shot: Shot,
        own: Box<Pending<Tones>>,
        sample: Box<Pending<Tones>>,
    },
}

/// Клип, с которым работают.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shot {
    pub(super) clip: ClipId,
    /// Прежняя подгонка этого клипа: новая встанет на её место.
    pub(super) matched: Option<EffectId>,
    /// Каким был номер кадра, когда о клипе спросили: более старые кадры его не показывают.
    asked_on: u64,
    /// На каком ходу выбора просили.
    asked: ChoiceTurn,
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

/// Ответ видеокарты, по которому пора менять документ.
struct Measured {
    shot: Shot,
    own: Tones,
    sample: Tones,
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
            Some(Work::Taking(shot) | Work::Looking(shot)) => Some(*shot),
            Some(Work::Counting { .. }) | None => None,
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
            Some(Work::Taking(_)) => CompareWork::Taking,
            Some(Work::Looking(_) | Work::Counting { .. }) => CompareWork::Matching,
        }
    }

    /// Двигает начатое дальше. Отдаёт измеренное, когда видеокарта всё посчитала.
    fn follow(
        &mut self,
        frame: Option<&PresentedFrame>,
        name_of: impl Fn(ClipId) -> String,
    ) -> Result<Option<Measured>> {
        let Some(worker) = &mut self.worker else {
            self.work = None;
            return Ok(None);
        };
        let picture_of = |shot: &Shot| {
            let frame = frame.filter(|frame| frame.number() > shot.asked_on)?;
            let own = frame.view(LookPurpose::ShotItself.tag())?;
            Some((frame.source()?, own))
        };
        match self.work.take() {
            None => {}
            Some(Work::Taking(shot)) => match picture_of(&shot) {
                Some((seen, own)) => {
                    self.taken += 1;
                    self.sample = Some(Sample {
                        number: self.taken,
                        shown: worker.textures.register(seen),
                        seen: seen.clone(),
                        own: own.clone(),
                        name: name_of(shot.clip),
                    });
                }
                None => self.work = Some(Work::Taking(shot)),
            },
            Some(Work::Looking(shot)) => match (picture_of(&shot), &self.sample) {
                (_, None) => {}
                (None, Some(_)) => self.work = Some(Work::Looking(shot)),
                (Some((_, own)), Some(sample)) => {
                    self.work = Some(Work::Counting {
                        shot,
                        own: Box::new(worker.painter.tones(own)?),
                        sample: Box::new(worker.painter.tones(&sample.own)?),
                    });
                }
            },
            Some(Work::Counting { shot, own, sample }) => {
                if let (Some(own), Some(sample)) = (own.poll()?, sample.poll()?) {
                    return Ok(Some(Measured { shot, own, sample }));
                }
                self.work = Some(Work::Counting { shot, own, sample });
            }
        }
        Ok(None)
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

fn is_shot(clip: &Clip) -> bool {
    let has_footage = matches!(
        clip.content(),
        ClipContent::Media(_) | ClipContent::Compound(_)
    );
    has_footage && clip.enabled() && clip.accepts_masks()
}

fn earlier_match(clip: &Clip) -> Option<EffectId> {
    let mut effects = clip.effects().instances().iter();
    let is_match = |effect: &&EffectInstance| effect.title() == MATCH_NAME && is_correction(effect);
    effects.find(is_match).map(EffectInstance::id)
}

impl EditorApp {
    /// Исполняет просьбы сравнения и готовит картинку для шторки.
    pub(super) fn follow_compare(&mut self, context: &egui::Context) {
        if !self.state.compare.is_open {
            self.samples.work = None;
            self.samples.before = None;
            self.state.compare.wish = None;
            self.state.compare.shown.left = None;
            return;
        }
        if let Some(wish) = self.state.compare.wish.take() {
            self.start_compare_work(wish);
        }
        let document = self.controller.document();
        let name_of = |clip| {
            let clip = document.clip(clip);
            clip.map_or_else(String::new, |clip| clip.name().to_owned())
        };
        let taken = self.samples.taken;
        match self.samples.follow(self.frames.current(), name_of) {
            Ok(Some(measured)) => {
                self.answering(measured.shot.asked, |app| app.apply_match(&measured));
            }
            Ok(None) => {}
            Err(error) => self.state.notify(notices::engine_error_text(&error)),
        }
        if self.samples.taken != taken {
            self.state.compare.against = Against::Sample;
        }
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
        let Some(frame) = self.frames.current() else {
            self.state.notify(NO_SHOT);
            return;
        };
        if wish == CompareWish::Match && self.samples.sample.is_none() {
            self.state.notify(NO_SAMPLE);
            return;
        }
        let (at, asked_on) = (frame.at(), frame.number());
        let document = self.controller.document();
        // Подгоняют выбранный клип, а если его в кадре нет — тот, что виден.
        let selected = document.sole_subject(self.state.selection().clips());
        let selected = selected.filter(|clip| {
            wish == CompareWish::Match && is_shot(clip) && clip.start() <= at && at < clip.end()
        });
        let Some(clip) = selected.or_else(|| shot_at(document, at)) else {
            self.state.notify(NO_SHOT);
            return;
        };
        let shot = Shot {
            clip: clip.id(),
            matched: match wish {
                CompareWish::Match => earlier_match(clip),
                // Образец берут вместе со всеми его правками.
                CompareWish::TakeSample => None,
            },
            asked_on,
            asked: self.turn_of_request(),
        };
        self.samples.work = Some(match wish {
            CompareWish::TakeSample => Work::Taking(shot),
            CompareWish::Match => Work::Looking(shot),
        });
    }

    /// Ставит на клип коррекцию подгонки или обновляет прежнюю. Один шаг отмены.
    fn apply_match(&mut self, measured: &Measured) {
        let Some(knobs) = matched_knobs(&measured.own, &measured.sample) else {
            self.state.notify(NOTHING_TO_MATCH);
            return;
        };
        let start = EffectKind::from(BuiltInEffect::Correction);
        let kind = knobs.iter().try_fold(start, |kind, (name, value)| {
            kind.with_value(property::Id::new(name)?, value)
        });
        let kind = kind.expect("у встроенной коррекции есть эти ручки");
        let Shot { clip, matched, .. } = measured.shot;
        // Пока считали, клип могли удалить, а его правку — снять.
        let Some(target) = self.controller.document().clip(clip) else {
            return;
        };
        let matched = matched.filter(|effect| target.effects().instance(*effect).is_some());
        // Пока считали, могли выбрать другое: тогда коррекция ложится молча.
        if !self.answers_late() {
            self.state.select_clip(clip);
        }
        self.apply_actions(vec![EditorAction::BeginGesture]);
        if let Some(effect) = matched {
            let replace = EditorCommand::SetClipEffectKind { clip, effect, kind };
            self.apply_actions(vec![EditorAction::Command(replace)]);
            if !self.answers_late() {
                self.state.reveal_effect(clip, effect);
            }
        } else if let Some(effect) = self.place_effect(clip, kind, EffectPlacement::Last) {
            let name = EffectName::new(MATCH_NAME);
            let rename = EditorCommand::RenameClipEffect { clip, effect, name };
            self.apply_actions(vec![EditorAction::Command(rename)]);
        }
        self.apply_actions(vec![EditorAction::CommitGesture]);
    }
}

#[cfg(test)]
#[path = "sample_desk_tests.rs"]
mod tests;
