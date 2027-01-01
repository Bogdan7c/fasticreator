//! Полный неизменяемый снимок монтажного смысла, без второго mutable Project.
//!
//! Валидированные Clip копируются как доменные значения: это сохраняет обе оси
//! scale, crop, все ключи и единственный evaluator Hold/Linear. Наружу доступны
//! только shared references, команд редактирования и interval-cache здесь нет.

mod equivalence;
pub mod particle;
mod source;
mod together;
pub mod tune;
mod wardrobe;
mod world;

pub use source::{PlaybackSource, SnapshotError};
pub use track::PlaybackTrack;
pub use world::Purpose;
pub(super) use world::{Bare, Company, Member, Part};
pub use world::{World, WorldMaker};
pub mod track;

use crate::model::creative::Transition;
use crate::model::ids::{CompoundId, MediaId};
use crate::model::knowledge::Knowledge;
use crate::model::physics::Bodies;
use crate::model::project::{
    ClipContent, MontageView, Project, SequenceId, Surrounded, TrackKind, describe_together,
};
use crate::model::settings::{AudioSettings, FrameSize, ProjectSettings};
use crate::model::time::Time;
use essence::{Essence, Words};
use media_engine::timeline::AfterEnd;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hasher as _};
use std::sync::Arc;
use together::Inside;
use track::PlaybackClip;
use wardrobe::Surroundings;

/// Owned runtime-план открытого монтажа вместе со всем, что в него вложено.
#[derive(Debug, Clone)]
pub struct PlaybackPlan {
    settings: ProjectSettings,
    sources: Vec<PlaybackSource>,
    montage: MontagePlan,
    /// Содержимое составных клипов, до которых можно дойти из открытого монтажа. Каждый лежит
    /// здесь один раз, сколько бы копий его ни показывало.
    compounds: BTreeMap<CompoundId, MontagePlan>,
    /// Тела, которые посчитают для него самого.
    bodies: Option<Arc<dyn Bodies>>,
}

/// Всё, что видно в снимке, без путей к файлам: на другом компьютере они другие. Файлы остаются по именам.
impl Essence for PlaybackPlan {
    fn tell(&self, words: &mut Words<'_>) {
        let Self {
            settings,
            sources,
            montage,
            compounds,
            // Это уже ответ расчёта.
            bodies: _,
        } = self;
        words.open();
        words.field("settings", settings);
        words.field("montage", montage);
        words.field("compounds", compounds);
        let files: Vec<_> = sources.iter().map(PlaybackSource::named).collect();
        words.field("sources", &files);
        words.close();
    }
}

/// Одинаковы планы одного и того же монтажа, кто бы и когда ни считал в нём тела.
impl PartialEq for PlaybackPlan {
    fn eq(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.sources == other.sources
            && self.montage == other.montage
            && self.compounds == other.compounds
    }
}

/// Один монтаж: дорожки и переходы. Порядок дорожек внутри каждой ветви сохраняет порядок
/// документа; original layer order остаётся доступен даже после разделения ветвей.
#[derive(Debug, Clone, PartialEq)]
pub struct MontagePlan {
    duration: Time,
    /// Кадр, в котором лежат клипы, когда монтаж вложен в другой. `None` — монтажа нет.
    frame: Option<FrameSize>,
    /// Что видно в клипе, который длиннее этого монтажа.
    after_end: AfterEnd,
    visual: PlaybackBranch,
    audio: PlaybackBranch,
    transitions: Vec<Transition>,
    view: Option<FrameSize>,
    forces: Vec<PlaybackClip>,
}

essence::essence! {
    struct MontagePlan { duration, frame, after_end, visual, transitions, view, forces }
    apart {
        audio: "это звук",
    }
}

/// Отдельная visual/audio ветвь, включая выключенные и пустые дорожки.
/// Активные queries фильтруют output, но сам snapshot сохраняет все дорожки.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackBranch {
    tracks: Vec<PlaybackTrack>,
}

essence::essence! {
    struct PlaybackBranch { tracks }
}

impl PlaybackPlan {
    /// Read-only boundary: вызывается с `controller.document()`, не меняет
    /// revision/history/savepoint и не читает selection или файловую систему.
    ///
    /// Служб никто не спрашивал: тела стоят там, где их отпустили, а кадр — каким снят. Так хватает тому, кому место
    /// клипов не важно.
    pub fn snapshot(project: &Project) -> Result<Self, SnapshotError> {
        Self::snapshot_with(project, &Knowledge::default(), None)
    }

    /// То же по ответам `knowledge` и вместе с физикой: каждый монтаж, в котором кто-то падает, отдаёт свой мир
    /// `worlds`. Тела из `knowledge` не берут: план считает свои.
    pub fn snapshot_with(
        project: &Project,
        knowledge: &Knowledge,
        worlds: Option<Arc<dyn WorldMaker>>,
    ) -> Result<Self, SnapshotError> {
        let around = Surroundings::of(knowledge, worlds);
        let sources = project
            .media_sources()
            .iter()
            .map(PlaybackSource::snapshot)
            .collect::<Result<Vec<_>, _>>()?;
        let (montage, bodies) = project
            .montage(project.open_sequence())
            .map(|montage| MontagePlan::snapshot(project, &montage, &around))
            .unwrap_or_default();
        let mut compounds = BTreeMap::new();
        let mut pending = montage.compounds();
        while let Some(id) = pending.pop() {
            if compounds.contains_key(&id) {
                continue;
            }
            // Ссылку на несуществующий составной клип документ не допускает.
            let inside = project.measured_for(id);
            if let Some(view) = inside.montage(SequenceId::Compound(id)) {
                let (inner, _) = MontagePlan::snapshot(&inside, &view, &around);
                pending.extend(inner.compounds());
                compounds.insert(id, inner);
            }
        }
        Ok(Self {
            settings: project.settings(),
            sources,
            montage,
            compounds,
            bodies,
        })
    }

    /// Тот же план, но из файлов в нём только те, из которых складывают картинку: остальная библиотека к ней не относится.
    #[must_use]
    pub(crate) fn with_drawn_files(mut self) -> Self {
        let drawn = self.picture_files();
        self.sources
            .retain(|source| drawn.contains(&source.resolved().media()));
        self
    }

    /// Тот же план, но клипы открытого монтажа в нём ещё никуда не поставлены: [`Clip::unplaced`].
    #[must_use]
    pub(crate) fn unplaced(&self) -> Self {
        let mut own = self.clone();
        let tracks = own.montage.visual.tracks.iter_mut();
        for clip in tracks.flat_map(PlaybackTrack::clips_mut) {
            clip.clip = clip.clip.unplaced();
        }
        own
    }

    /// Мир открытого монтажа без самого плана: по нему узнают, та же ли это физика. `None` — в монтаже никто не падает.
    pub(crate) fn world_of(project: &Project, knowledge: &Knowledge) -> Option<World> {
        let around = Surroundings::of(knowledge, None);
        let montage = project.montage(project.open_sequence())?;
        let joined = project.joined_in(&montage, &around.knowledge);
        let whole = Surrounded::of(project, &montage, &joined);
        World::of(&montage, &joined, &whole, &around.knowledge)
    }

    /// Геометрия, точный FPS, preview quality и настройки общего звука.
    pub fn settings(&self) -> ProjectSettings {
        self.settings
    }
    /// Полная длительность, включая скрытые/выключенные дорожки и gaps.
    pub fn duration(&self) -> Time {
        self.montage.duration
    }
    /// Подтверждённые описания источников, включая пока неиспользуемые материалы.
    pub fn sources(&self) -> &[PlaybackSource] {
        &self.sources
    }
    /// Тела открытого монтажа. `None` — в нём никто не падает.
    pub fn bodies(&self) -> Option<Arc<dyn Bodies>> {
        self.bodies.clone()
    }

    /// Число, по которому видно, что звучать монтаж стал иначе. Годится, только пока программа работает: на диск его не кладут.
    ///
    /// Сюда входит всё, из чего складывают звук: настройки, дорожки, клипы, стыки и файлы, в том числе внутри составных. Чего на
    /// звуковых дорожках нет, то числа не меняет. Клип переименовали — меняет: лучше посчитать лишний раз, чем поверить старому.
    pub fn sound_print(&self) -> u64 {
        let files = self.files_of(|own| &own.audio);
        let heard = self.every_montage();
        let heard = heard.map(|own| (own.duration, &own.audio, &own.transitions));
        let heard: Vec<_> = heard.collect();
        digest_of(&(self.settings.audio(), self.sources_among(&files), heard))
    }

    /// То же о картинке: кадр, дорожки, стыки и файлы, в том числе внутри составных. Громкость его не меняет.
    pub fn picture_print(&self) -> u64 {
        let files = self.picture_files();
        let seen = self.every_montage();
        let seen: Vec<_> = seen
            .map(|own| {
                let frame = (own.duration, own.frame, own.after_end, own.view);
                (frame, &own.visual, &own.transitions, &own.forces)
            })
            .collect();
        let settings = self.settings.with_audio(AudioSettings::default());
        digest_of(&(settings, self.sources_among(&files), seen))
    }

    /// Файлы, из которых складывают картинку.
    pub fn picture_files(&self) -> BTreeSet<MediaId> {
        self.files_of(|own| &own.visual)
    }

    fn files_of(&self, side: impl Fn(&MontagePlan) -> &PlaybackBranch) -> BTreeSet<MediaId> {
        let tracks = self.every_montage().flat_map(|own| side(own).tracks());
        let clips = tracks.flat_map(PlaybackTrack::clips);
        let files = clips.filter_map(|clip| match clip.content() {
            ClipContent::Media(media) => Some(*media),
            // Своя картинка каждой частицы.
            ClipContent::Simulation(simulation) => simulation.media(),
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Adjustment
            | ClipContent::Compound(_)
            | ClipContent::Group { .. }
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Force => None,
        });
        files.collect()
    }

    fn sources_among(&self, files: &BTreeSet<MediaId>) -> Vec<&PlaybackSource> {
        let sources = self.sources.iter();
        let sources = sources.filter(|source| files.contains(&source.resolved().media()));
        sources.collect()
    }

    pub fn montage(&self) -> &MontagePlan {
        &self.montage
    }
    pub fn compound(&self, id: CompoundId) -> Option<&MontagePlan> {
        self.compounds.get(&id)
    }
    /// Содержимое составного клипа, каким его видит эта копия.
    pub fn inside_of<'a>(&'a self, clip: &'a PlaybackClip) -> Option<&'a MontagePlan> {
        match clip.content() {
            ClipContent::Compound(id) => clip.dressed().or_else(|| self.compound(*id)),
            _ => None,
        }
    }
    /// Открытый монтаж и всё, что в него вложено.
    pub fn every_montage(&self) -> impl Iterator<Item = &MontagePlan> {
        let shared = std::iter::once(&self.montage).chain(self.compounds.values());
        shared.flat_map(MontagePlan::with_dressed)
    }
    /// Виден ли в момент `at` хоть один из материалов `media`, пусть и внутри составного клипа.
    pub fn shows_any_of(&self, media: &HashSet<MediaId>, at: Time) -> bool {
        self.montage_shows(&self.montage, media, at)
    }

    fn montage_shows(&self, montage: &MontagePlan, media: &HashSet<MediaId>, at: Time) -> bool {
        montage
            .visual
            .tracks
            .iter()
            .filter(|track| track.contributes_to_output())
            .flat_map(PlaybackTrack::clips)
            .filter(|clip| clip.timeline().contains(at))
            .any(|clip| match clip.content() {
                ClipContent::Media(id) => media.contains(id),
                ClipContent::Compound(_) => self
                    .inside_of(clip)
                    .is_some_and(|inner| self.montage_shows(inner, media, clip.source_time_at(at))),
                ClipContent::Simulation(simulation) => {
                    simulation.media().is_some_and(|id| media.contains(&id))
                }
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Matter
                | ClipContent::Instrument(_)
                | ClipContent::Force => false,
            })
    }
}

/// Число вместо длинного описания. Годится, только пока программа работает: на диск его не кладут.
fn digest_of(described: &impl std::fmt::Debug) -> u64 {
    struct Digest(DefaultHasher);
    impl std::fmt::Write for Digest {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.write(text.as_bytes());
            Ok(())
        }
    }
    let mut digest = Digest(DefaultHasher::new());
    // Запись в счётчик отказать не может.
    let _ = describe_together(|| write!(digest, "{described:?}"));
    digest.0.finish()
}

impl MontagePlan {
    /// `around` — копия графики, внутри которой этот монтаж лежит. Вместе с планом — тела монтажа, если в нём кто-то
    /// падает.
    fn snapshot(
        project: &Project,
        montage: &MontageView,
        around: &Surroundings,
    ) -> (Self, Option<Arc<dyn Bodies>>) {
        let maker = around.worlds.as_ref();
        // Без расчёта и общий мир ни к чему: каждая графика рисуется как есть.
        let joined = maker.map(|_| project.joined_in(montage, &around.knowledge));
        let mut joined = joined.unwrap_or_default();
        let whole = Surrounded::of(project, montage, &joined);
        let world = maker.and_then(|_| World::of(montage, &joined, &whole, &around.knowledge));
        let forces = match &world {
            Some(world) => world.unseen(),
            None => {
                joined.clear();
                World::forces_on_the_rest(project, montage, &around.knowledge)
            }
        };
        let everyone = world.as_ref().filter(|_| !joined.is_empty());
        let everyone = everyone.map(World::everyone).unwrap_or_default();
        let bodies = maker
            .zip(world)
            .map(|(maker, world)| maker.bodies_of(world));
        // Дальше клипы спрашивают о своём месте тела этого самого монтажа.
        let around = &around.with_bodies(project, bodies.clone());
        let insides: Vec<_> = joined
            .into_iter()
            .map(|own| Inside::of(own, &whole, &everyone, around))
            .collect();
        let mut visual = PlaybackBranch::default();
        let mut audio = PlaybackBranch::default();
        let views = project.lookout(montage.tracks(), &around.knowledge);
        for (layer_order, track) in montage.tracks().iter().enumerate() {
            let branch = match track.kind() {
                TrackKind::Video | TrackKind::Text => &mut visual,
                TrackKind::Audio => &mut audio,
            };
            branch.tracks.push(PlaybackTrack::snapshot(
                &views,
                track,
                layer_order,
                around,
                &insides,
            ));
        }
        let plan = Self {
            duration: montage.duration(),
            frame: Some(project.settings().material_frame()),
            after_end: if project.are_drawn(montage.clips()) {
                AfterEnd::LastFrame
            } else {
                AfterEnd::Empty
            },
            visual,
            audio,
            // Общий ordered список сохраняет также переходы audio-дорожек,
            // разрешённые моделью. Исполнитель маршрутизирует их по clip IDs.
            transitions: montage.transitions().to_vec(),
            view: Some(project.frame_of(montage.tracks())),
            forces,
        };
        (plan, bodies)
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }
    pub const fn frame(&self) -> Option<FrameSize> {
        self.frame
    }
    pub const fn visual(&self) -> &PlaybackBranch {
        &self.visual
    }
    pub const fn audio(&self) -> &PlaybackBranch {
        &self.audio
    }
    pub const fn after_end(&self) -> AfterEnd {
        self.after_end
    }
    /// Кадр, в котором монтаж показан: точки мест у клипов — его.
    pub(crate) const fn view(&self) -> Option<FrameSize> {
        self.view
    }
    /// Силы, которые толкают тела и частицы монтажа. На дорожках снимка их нет: рисовать там нечего.
    pub(crate) fn forces(&self) -> &[PlaybackClip] {
        &self.forces
    }
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    /// Этот монтаж и собственное содержимое копий, которые в нём лежат.
    fn with_dressed(&self) -> Vec<&Self> {
        let own = self.clips().filter_map(PlaybackClip::dressed);
        let own = own.flat_map(Self::with_dressed);
        std::iter::once(self).chain(own).collect()
    }

    pub fn clips(&self) -> impl Iterator<Item = &PlaybackClip> {
        let tracks = self.visual.tracks.iter().chain(&self.audio.tracks);
        tracks.flat_map(PlaybackTrack::clips)
    }

    /// Составные клипы, общее содержимое которых нужно этому монтажу. Копия со своими значениями берёт
    /// вместо него собственное, а оно — свои.
    pub(crate) fn compounds(&self) -> Vec<CompoundId> {
        self.clips()
            .flat_map(|clip| match (clip.content(), clip.dressed()) {
                (_, Some(own)) => own.compounds(),
                (ClipContent::Compound(id), None) => vec![*id],
                _ => Vec::new(),
            })
            .collect()
    }
}

impl Default for MontagePlan {
    fn default() -> Self {
        Self {
            duration: Time::ZERO,
            frame: None,
            after_end: AfterEnd::Empty,
            visual: PlaybackBranch::default(),
            audio: PlaybackBranch::default(),
            transitions: Vec::new(),
            view: None,
            forces: Vec::new(),
        }
    }
}

impl PlaybackBranch {
    /// Read-only дорожки; их клипы остаются отдельными instances по ClipId.
    pub fn tracks(&self) -> &[PlaybackTrack] {
        &self.tracks
    }
}

#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod tests;
