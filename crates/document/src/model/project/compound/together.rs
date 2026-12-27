//! Графика, у которой внутри падают вместе с тем, что снаружи.
//!
//! У каждого монтажа своя физика, поэтому буквы двух соседних график друг друга не видят. Роль «Inside» ставит детали
//! графики в монтаж, где она лежит: в его время и в его кадр. Документ при этом не меняется — это снимок, по которому
//! считают общий мир, а рисуется графика по-прежнему одним слоем.
use super::{
    LostOnUnfold, Project, SequenceId, Track, renumber::CopiedLinks, unfold::own_settings,
};
use crate::model::{
    belonging::{Belonging, Stance},
    clip_style::ClipStyle,
    creative::Transition,
    ids::CompoundId,
    keyframe::{ClipKeyframes, KeyframeParameter, MotionPath, ParameterTracks, StyleParameter},
    physics::{BodyBoard, PhysicsRole},
    project::{Clip, ClipMotion, MontageView},
};
use std::{collections::HashSet, fmt};

/// Двигает ли ручка клип по кадру.
const fn places(parameter: StyleParameter) -> bool {
    use StyleParameter as Style;
    matches!(
        parameter,
        Style::PositionX | Style::PositionY | Style::Scale | Style::ScaleY | Style::Rotation
    )
}

/// Графика вместе со своими деталями на местах монтажа, где она лежит.
#[derive(Debug, Clone)]
pub struct Joined {
    /// Её клип без места в кадре: детали уже стоят там, где их видно.
    pub holder: Clip,
    pub tracks: Vec<Track>,
    pub transitions: Vec<Transition>,
}

/// Почему графика не может падать вместе с остальными. Тогда у неё, как обычно, свой мир.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptApart {
    /// Скорость, обратный ход: время внутри идёт не так, как снаружи.
    Retimed,
    /// Растянута по одной стороне: тела так не тянутся.
    Stretched,
    /// Графику подвинули, а на ней самой стоят эффекты, маски или движения: они рассчитаны на её собственный кадр.
    Dressed,
    /// Ручки, вынесенные наружу, движутся: внутри мир считают по одному набору значений.
    Driven,
}

impl fmt::Display for KeptApart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Retimed => "Play the graphic at normal speed to let it join in",
            Self::Stretched => "Scale the graphic evenly to let it join in",
            Self::Dressed => {
                "The graphic is moved and has its own effects, masks, or animation. Put them on what is inside to let it join in"
            }
            Self::Driven => "Remove the keyframes from the knobs of the graphic to let it join in",
        })
    }
}

impl Clip {
    /// Падает ли содержимое этой графики вместе с тем, что вокруг.
    pub fn joins_in(&self) -> bool {
        self.physics()
            .is_some_and(|own| own.role() == PhysicsRole::Inside)
    }

    /// Стоит ли клип ровно посреди кадра, не увеличенный и ни за кем не едущий.
    fn is_at_home(&self) -> bool {
        Stance::of_style(&self.style) == Stance::of_style(&ClipStyle::default())
            && !self.style_moves()
            && self.follow.is_none()
            && self.belonging.is_none()
            && self.beside.is_none()
    }

    fn style_moves(&self) -> bool {
        let mut knobs = StyleParameter::ALL.into_iter().filter(|knob| places(*knob));
        self.moves(KeyframeParameter::Position) || knobs.any(|knob| self.moves(knob.into()))
    }
}

impl Project {
    /// Есть ли внутри графики кому участвовать в физике.
    pub fn has_physics_inside(&self, compound: CompoundId) -> bool {
        let montage = self.montage(SequenceId::Compound(compound));
        montage.is_some_and(|montage| {
            let mut clips = montage.clips();
            clips.any(|clip| clip.enabled() && (clip.physics().is_some() || clip.has_ripples()))
        })
    }

    /// Что мешает графике падать вместе с остальными. `None` — ничего.
    pub fn kept_apart(&self, clip: &Clip) -> Option<KeptApart> {
        if !clip.speed().is_normal() || clip.motion() != ClipMotion::Forward {
            return Some(KeptApart::Retimed);
        }
        if clip.outside().is_some_and(|outside| outside.moves()) {
            return Some(KeptApart::Driven);
        }
        if self.is_at_home_here(clip) {
            return None;
        }
        let [across, down] = [clip.style.scale_x(), clip.style.scale_y()];
        if (across - down).abs() > across.abs() * 1e-3 {
            return Some(KeptApart::Stretched);
        }
        let is_cropped = clip.style.crop != ClipStyle::default().crop;
        let is_dressed = own_settings(clip).any(|setting| {
            matches!(
                setting,
                LostOnUnfold::Effects
                    | LostOnUnfold::Masks
                    | LostOnUnfold::Pins
                    | LostOnUnfold::Copies
            )
        });
        (is_dressed || is_cropped || !clip.motions.is_empty()).then_some(KeptApart::Dressed)
    }

    fn is_at_home_here(&self, clip: &Clip) -> bool {
        let growth = clip.compound().map_or(1.0, |inner| self.growth_of(inner));
        clip.is_at_home() && (growth - 1.0).abs() < 1e-3
    }

    /// Графики монтажа, содержимое которых падает вместе с ним, по порядку дорожек.
    pub fn joined_in(&self, montage: &MontageView<'_>) -> Vec<Joined> {
        // Детали носят свои обычные номера, пока их графика в монтаже одна. Второй её копии нужны другие.
        let mut known: HashSet<CompoundId> = HashSet::new();
        let mut ids = self.ids.clone();
        let mut joined = Vec::new();
        let tracks = montage.tracks().iter().filter(|track| track.visible());
        for clip in tracks.flat_map(Track::clips) {
            let Some(compound) = clip.compound() else {
                continue;
            };
            if !clip.enabled() || !clip.joins_in() || self.kept_apart(clip).is_some() {
                continue;
            }
            // Что не разворачивается, то падает само по себе: так же, как без этой роли.
            let Ok(mut contents) = self.shown_part(SequenceId::Compound(compound), clip) else {
                continue;
            };
            if !known.insert(compound) {
                contents.renumber(&mut ids, &mut CopiedLinks::default());
            }
            let parts = contents.tracks.iter_mut();
            self.grow_parts_of(compound, parts.flat_map(|track| &mut track.clips));
            let is_moved = !self.is_at_home_here(clip);
            for part in contents
                .tracks
                .iter_mut()
                .flat_map(|track| &mut track.clips)
            {
                if is_moved && part.belonging.is_none() && part.has_place() {
                    part.belonging = Some(Belonging {
                        pieces: vec![clip.id()],
                        home: Stance::of_style(&ClipStyle::default()),
                    });
                }
                // Графика внутри графики остаётся со своим миром.
                if part.joins_in() {
                    part.physics = None;
                }
            }
            let mut holder = clip.clone();
            holder.source_start = clip.start();
            if is_moved {
                holder.stand_still();
            }
            joined.push(Joined {
                holder,
                tracks: contents.tracks,
                transitions: contents.transitions.into_own(),
            });
        }
        joined
    }
}

impl Clip {
    /// Клип посреди кадра, без хода по нему. Прозрачность, наложение и появление остаются.
    fn stand_still(&mut self) {
        let home = ClipStyle::default();
        self.style.pivot = home.pivot;
        self.style.put_middle(home.middle());
        self.style.rotation = home.rotation;
        self.style.set_scale_axes(home.scale_x(), home.scale_y());
        let kept = self.keyframes.iter().filter(|(knob, _)| !places(*knob));
        let kept = kept.map(|(knob, track)| (knob, track.clone()));
        self.keyframes =
            ClipKeyframes::new(ParameterTracks::from_tracks(kept), MotionPath::default());
        (self.follow, self.belonging, self.beside) = (None, None, None);
    }
}

/// Монтаж вместе с деталями график, которые в него вошли: среди этих дорожек клипы ищут своих соседей.
pub struct Surrounded {
    project: Project,
    /// `None` — это дорожки самого проекта: монтаж открыт.
    tracks: Option<Vec<Track>>,
}

impl Surrounded {
    pub fn of(project: &Project, montage: &MontageView<'_>, joined: &[Joined]) -> Self {
        let own = montage.tracks().iter();
        let whole = own.chain(joined.iter().flat_map(|own| &own.tracks));
        let whole: Vec<Track> = whole.cloned().collect();
        if std::ptr::eq(montage.tracks(), project.tracks()) {
            let mut surrounded = project.clone();
            *surrounded.tracks_mut() = whole;
            return Self {
                project: surrounded,
                tracks: None,
            };
        }
        Self {
            project: project.clone(),
            tracks: Some(whole),
        }
    }

    pub const fn project(&self) -> &Project {
        &self.project
    }

    pub fn tracks(&self) -> &[Track] {
        self.tracks.as_deref().unwrap_or(self.project.tracks())
    }

    #[must_use]
    pub fn with_bodies(&self, bodies: BodyBoard) -> Self {
        Self {
            project: self.project.with_bodies(bodies),
            tracks: self.tracks.clone(),
        }
    }
}
