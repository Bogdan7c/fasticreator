//! Owned экземпляры клипов и порядок дорожек без editing APIs и lazy caches.
use super::particle::ParticleCard;
use super::tune::Tune;
use super::wardrobe::{Dressed, Surroundings, Wardrobe};
use super::{together::Inside, world::Part};
use crate::copies_guide::{LedGuide, copies_lead_at, particle_guide_at};
use crate::model::clip_style::ClipStyle;
use crate::model::copies::Copies;
use crate::model::creative::EffectStack;
use crate::model::ear::SoundKey;
use crate::model::ids::{ClipId, EffectId, MediaId, TrackId};
use crate::model::keyframe::{ClipKeyframes, StyleParameter};
use crate::model::knowledge::Knowledge;
use crate::model::mask::{Mask, MaskLook, MaskStack};
use crate::model::matte::Matte;
use crate::model::media::MediaKind;
use crate::model::motion::{Actor, ClipMotions, Crowd, Edge, Pose, PosedLook, Subject};
use crate::model::motion_blur::{BlurSamples, ShutterAngle};
use crate::model::performance::Performance;
use crate::model::physics::{
    Bodies, ComesFrom, LinkKind, Physics, PhysicsKnob, PhysicsRole, Pieces, Strike,
};
use crate::model::pins::Pins;
use crate::model::project::{
    Clip, ClipContent, ClipFades, ClipMotion, ClipSights, HeldEnds, LaidArea, Project,
    SpeedStretch, Track, TrackKind,
};
use crate::model::ruler::{self, SeenShape};
use crate::model::settings::FrameSize;
use crate::model::shape::Shape;
use crate::model::simulation::Simulation;
use crate::model::sound_care::VoiceCare;
use crate::model::sound_mix::TrackMix;
use crate::model::speed_curve::{SpeedCurve, SpeedRendering};
use crate::model::steadiness::SteadyOrder;
use crate::model::text::TextPresentation;
use crate::model::time::{Time, TimeRange};
use crate::model::{motion::Sketch, repaint::Repaint};
use crate::model::{project::WatchedSurface, tracking::WatchedSight};
use crate::solids::{Posed, carrier_posture_at, line_posture_at, stage_of};
use media_engine::timeline::{CopyWave, GasFlow, Guide, GuideLead, MatterFlow, WaveFlow};
use projection::Projection;
use std::{
    fmt::{Debug, Formatter},
    sync::Arc,
};

/// Текст не заявляет несуществующий video stream, в отличие от legacy Clip::stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedStream {
    Media(MediaKind),
    GeneratedText,
    /// Фигура: её рисует сам редактор.
    GeneratedShape,
    /// Частицы: каждый их кадр считает видеокарта.
    Simulated,
    /// Инструмент: звук считает граф, а не файл.
    Played,
    /// Группа: своей картинки у неё нет.
    Nothing,
    /// Слой эффектов: материала нет, есть только то, что он меняет.
    Adjustment(MediaKind),
    /// Картинка или звук другого монтажа.
    Compound(MediaKind),
}

impl SelectedStream {
    /// Что клип берёт из своего материала — файла или другого монтажа.
    pub fn of_material(self) -> Option<MediaKind> {
        match self {
            Self::Media(kind) | Self::Compound(kind) => Some(kind),
            Self::GeneratedText
            | Self::GeneratedShape
            | Self::Simulated
            | Self::Played
            | Self::Nothing
            | Self::Adjustment(_) => None,
        }
    }
}

/// Копия валидированного клипа. Приватный Clip не выдаётся наружу: API снимка
/// не зависит от будущего появления команд редактирования в доменной модели.
#[derive(Clone, PartialEq)]
pub struct PlaybackClip {
    pub(super) clip: Clip,
    /// Предметы, за которыми едут клип и его маски.
    sights: ClipSights,
    /// Просьба убрать тряску вместе с соседними кусками того же ролика.
    steady: Option<SteadyOrder>,
    /// Каким затвором его снимают, пока он движется по кадру. `None` — он резкий или стоит.
    shutter: Option<Shutter>,
    /// Собственное содержимое графики, если копия поменяла в ней что-то своё.
    pub(super) inside: Option<Arc<Dressed>>,
    /// Откуда брать значения, которые движутся снаружи графики, внутри которой клип лежит.
    pub(super) wardrobe: Option<Arc<Wardrobe>>,
    /// Картинка каждой частицы.
    card: Option<Arc<ParticleCard>>,
    /// Что клип играет. `None` — он не инструмент.
    tune: Option<Arc<Tune>>,
}

essence::essence! {
    struct PlaybackClip { clip, sights, steady, shutter, inside, wardrobe, card }
    apart {
        tune: "это звук, а слышат его через `sights` и ручки",
    }
}

/// У клипа без инструмента нот нет, и в сообщении об ошибке о них ни слова.
impl Debug for PlaybackClip {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            clip,
            sights,
            steady,
            shutter,
            inside,
            wardrobe,
            card,
            tune,
        } = self;
        let mut text = out.debug_struct("PlaybackClip");
        text.field("clip", clip)
            .field("sights", sights)
            .field("steady", steady)
            .field("shutter", shutter)
            .field("inside", inside)
            .field("wardrobe", wardrobe)
            .field("card", card);
        if let Some(tune) = tune {
            text.field("tune", tune);
        }
        text.finish()
    }
}

/// Затвор клипа вместе с тем, из скольких мест складывать смаз.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shutter {
    pub angle: ShutterAngle,
    pub samples: BlurSamples,
}

essence::essence! {
    struct Shutter { angle, samples }
}

/// Порядок слоя — индекс дорожки в документе до разделения visual/audio.
/// Visible/muted сохраняются независимо: snapshot ничего молча не исключает.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackTrack {
    id: TrackId,
    kind: TrackKind,
    layer_order: usize,
    visible: bool,
    muted: bool,
    mix: TrackMix,
    effects: EffectStack,
    /// Клипы молчат: дорожка выключена или слушают соло других.
    silenced: bool,
    clips: Vec<PlaybackClip>,
}

essence::essence! {
    struct PlaybackTrack { id, kind, layer_order, visible, effects, clips }
    apart {
        muted: "это звук",
        mix: "это звук",
        silenced: "это звук",
    }
}

impl PlaybackTrack {
    /// `neighbours` — все дорожки того же монтажа.
    pub(super) fn snapshot(
        project: &Project,
        track: &Track,
        layer_order: usize,
        neighbours: &[Track],
        around: &Surroundings,
        joined: &[Inside],
    ) -> Self {
        Self {
            id: track.id(),
            kind: track.kind(),
            layer_order,
            visible: track.visible(),
            muted: track.muted(),
            mix: track.mix(),
            effects: track.effects().clone(),
            silenced: project.is_silenced(track, neighbours),
            clips: track
                .clips()
                .iter()
                // Группа только ведёт клипы, а сила — тела: рисовать и озвучивать у них нечего.
                .filter(|clip| !clip.is_group() && !clip.is_force())
                .map(|clip| {
                    // Содержимое графики, вошедшей в общий мир, уже стоит на местах монтажа.
                    if let Some(inside) = joined.iter().find(|own| own.holder.id() == clip.id()) {
                        let holder = &inside.holder;
                        let mut own = PlaybackClip::alone(
                            project,
                            track,
                            neighbours,
                            holder,
                            &around.knowledge,
                        );
                        own.inside = Some(inside.content.clone());
                        return own;
                    }
                    let mut own =
                        PlaybackClip::alone(project, track, neighbours, clip, &around.knowledge);
                    own.wardrobe.clone_from(&around.wardrobe);
                    if around.drives(clip.id()) {
                        own.shutter = own.shutter.or_else(|| shutter_of(clip, project));
                    }
                    own.inside = Dressed::of(project, &own, around);
                    own
                })
                .collect(),
        }
    }
    /// Устойчивый адрес дорожки.
    pub fn id(&self) -> TrackId {
        self.id
    }
    /// Видео, текст или звук.
    pub fn kind(&self) -> TrackKind {
        self.kind
    }
    /// Исходный порядок, совпадающий с порядком документа, а не обратный z-index.
    pub fn layer_order(&self) -> usize {
        self.layer_order
    }
    /// Единое правило участия в output: visible управляет video/text,
    /// mute управляет audio. «Глаз» звуковой дорожки не выключает её звук.
    /// Queries и capability report используют одну и ту же семантику.
    pub fn contributes_to_output(&self) -> bool {
        match self.kind {
            TrackKind::Video | TrackKind::Text => self.visible,
            TrackKind::Audio => !self.muted,
        }
    }
    /// Эффекты на всю дорожку.
    pub fn effects(&self) -> &EffectStack {
        &self.effects
    }

    pub fn mix(&self) -> TrackMix {
        self.mix
    }
    /// Слышны ли сами клипы. Слои эффектов дорожки подчиняются только её выключателю.
    pub fn clips_are_heard(&self) -> bool {
        !self.silenced
    }
    /// Все экземпляры, включая overlaps; одинаковый MediaId не объединяет clips.
    pub fn clips(&self) -> &[PlaybackClip] {
        &self.clips
    }

    pub(super) fn clips_mut(&mut self) -> &mut [PlaybackClip] {
        &mut self.clips
    }
}

fn shutter_of(clip: &Clip, project: &Project) -> Option<Shutter> {
    let blur = project.settings().motion_blur();
    let angle = clip.blur().shutter(blur)?;
    let samples = blur.samples;
    Some(Shutter { angle, samples })
}

impl PlaybackClip {
    /// Клип сам по себе: без того, что он или его монтаж берут снаружи.
    pub(super) fn alone(
        project: &Project,
        track: &Track,
        neighbours: &[Track],
        clip: &Clip,
        knowledge: &Knowledge,
    ) -> Self {
        let shutter = shutter_of(clip, project).filter(|_| clip.moves_on_screen());
        Self {
            clip: clip.clone(),
            sights: project.sights_among(neighbours, clip, knowledge),
            steady: track.steady_order_of(clip),
            shutter,
            inside: None,
            wardrobe: None,
            card: ParticleCard::of(project, track, neighbours, clip, knowledge).map(Arc::new),
            tune: Tune::of(project, clip),
        }
    }

    /// Все клипы открытого монтажа по отдельности.
    pub(super) fn alone_in(project: &Project, knowledge: &Knowledge) -> Vec<Self> {
        let tracks = project.tracks();
        let clips = tracks.iter().flat_map(|track| {
            let clips = track.clips().iter();
            clips.map(move |clip| Self::alone(project, track, tracks, clip, knowledge))
        });
        clips.collect()
    }

    pub fn shutter(&self) -> Option<Shutter> {
        self.shutter
    }
    /// Устойчивый адрес отдельного монтажного экземпляра.
    pub fn id(&self) -> ClipId {
        self.clip.id()
    }
    /// Ссылка на source либо полный текст без потерь.
    pub fn content(&self) -> &ClipContent {
        self.clip.content()
    }
    /// Выбранный stream существует только для media clips.
    pub fn selected_stream(&self) -> SelectedStream {
        match self.clip.content() {
            ClipContent::Media(_) => SelectedStream::Media(self.clip.stream()),
            ClipContent::Text { .. } => SelectedStream::GeneratedText,
            ClipContent::Shape(_) => SelectedStream::GeneratedShape,
            ClipContent::Simulation(_) | ClipContent::Matter => SelectedStream::Simulated,
            ClipContent::Group { .. } | ClipContent::Force => SelectedStream::Nothing,
            ClipContent::Adjustment => SelectedStream::Adjustment(self.clip.stream()),
            ClipContent::Compound(_) => SelectedStream::Compound(self.clip.stream()),
            ClipContent::Instrument(_) => SelectedStream::Played,
        }
    }
    /// Полуоткрытый монтажный интервал.
    pub fn timeline(&self) -> TimeRange {
        self.clip.timeline()
    }
    /// Начало trim в исходном материале.
    pub fn source_start(&self) -> Time {
        self.clip.source_start()
    }
    /// Скорость целиком, вместе с её точками.
    pub fn speed(&self) -> &SpeedCurve {
        self.clip.speed()
    }
    pub fn speed_rendering(&self) -> SpeedRendering {
        self.clip.speed_rendering()
    }
    /// Отрезки постоянной скорости от начала клипа.
    pub fn stretches(&self) -> Vec<SpeedStretch> {
        self.clip.stretches()
    }
    /// Обе оси scale, crop и все базовые visual/audio параметры модели.
    pub fn motion(&self) -> ClipMotion {
        self.clip.motion()
    }

    /// Момент исходника, который виден в момент монтажа.
    pub fn source_time_at(&self, project_time: Time) -> Time {
        self.clip.source_time_at(project_time)
    }

    pub fn enabled(&self) -> bool {
        self.clip.enabled()
    }

    /// Сколько вырезано между этим клипом и следующим, см. [`Clip::cut_before`].
    pub fn cut_before(&self, next: &Self) -> Option<Time> {
        self.clip.cut_before(&next.clip)
    }

    /// Какой кусок материала показан.
    pub fn source_range(&self) -> crate::model::time::TimeSpan {
        self.clip.source_range()
    }
    /// Момент монтажа, в который слышен момент материала; за краями клипа — тоже.
    pub fn timeline_time_of(&self, source: Time) -> Time {
        self.clip.timeline_time_of(source)
    }
    /// Во сколько раз клип меняет размах волны в момент от своего начала.
    pub fn loudness_at(&self, local: Time) -> f32 {
        self.clip.loudness_at(local)
    }
    pub fn voice_care(&self) -> VoiceCare {
        self.clip.voice_care()
    }
    /// Просьба убрать тряску. `None` — картинка остаётся как снята.
    pub fn steady_order(&self) -> Option<SteadyOrder> {
        self.steady
    }
    /// Файлы, под звук которых клип живёт: их нет — и картинка у него другая.
    pub(crate) fn listened_files(&self) -> impl Iterator<Item = MediaId> {
        let sounds = self.clip.listened_sounds().into_iter();
        sounds.filter_map(|sound| match sound {
            SoundKey::File(file) => Some(file.media()),
            // Инструмент играет без файлов.
            SoundKey::Played(_) => None,
        })
    }
    /// Каким инструментом клип играет и как стоят его ручки. `None` — он не инструмент.
    pub fn performance(&self) -> Option<&Performance> {
        self.clip.performance()
    }
    /// Что он играет, уже на своих местах монтажа.
    pub fn tune(&self) -> Option<&Tune> {
        self.tune.as_deref()
    }
    /// Одинаково ли клипы играют: тем же инструментом с теми же ручками те же ноты.
    pub(super) fn plays_same_as(&self, other: &Self) -> bool {
        let instrument = |clip: &Self| clip.performance().and_then(|own| own.found().cloned());
        self.tune == other.tune && instrument(self) == instrument(other)
    }
    pub fn fades(&self) -> ClipFades {
        self.clip.fades()
    }

    pub fn style(&self) -> &ClipStyle {
        self.clip.style()
    }
    /// Все clip-local ключи и interpolation, без предварительного sampling.
    pub fn keyframes(&self) -> &ClipKeyframes {
        self.clip.keyframes()
    }
    /// Оформление title/subtitle и его origin; для media отсутствует.
    pub fn text_presentation(&self) -> Option<&TextPresentation> {
        self.clip.text_presentation()
    }
    pub fn shape(&self) -> Option<&Shape> {
        self.clip.shape()
    }
    /// Частицы клипа. `None` — он показывает не их.
    pub fn simulation(&self) -> Option<&Simulation> {
        self.clip.simulation()
    }
    /// Картинка каждой частицы. `None` — она у них готовая или её не выбрали.
    pub fn particle_card(&self) -> Option<&ParticleCard> {
        self.card.as_deref()
    }
    /// См. [`Clip::local_time_of_source`].
    pub fn local_time_of_source(&self, source: Time) -> Time {
        self.clip.local_time_of_source(source)
    }
    /// Край клипа, с которого летят частицы.
    pub(crate) fn particle_guide_at(&self, project_time: Time) -> Option<LedGuide> {
        particle_guide_at(&self.clip, project_time, &self.sights)
    }
    /// Движет ли масштаб клипа что-нибудь: ключи или другая ручка.
    pub fn scale_moves(&self) -> bool {
        [StyleParameter::Scale, StyleParameter::ScaleY]
            .into_iter()
            .any(|knob| self.clip.moves(knob.into()))
    }
    /// Ordered stack с IDs, enabled-state и неизвестными видами.
    pub fn masks(&self) -> &MaskStack {
        self.clip.masks()
    }

    /// Форма, которую клип показывает другим.
    pub fn silhouette(&self) -> &MaskStack {
        self.clip.silhouette()
    }

    pub fn effects(&self) -> &EffectStack {
        self.clip.effects()
    }
    /// Момент проекта в шкале клипа; за краями — ближайший край.
    pub fn local_time(&self, at: Time) -> Time {
        self.clip.local_time(at)
    }
    /// Идут ли клипы, их маски и ручки за одним и тем же, и одинаково ли это видно.
    pub(super) fn follows_same_as(&self, other: &Self) -> bool {
        self.clip.follow() == other.clip.follow()
            && self.clip.belonging() == other.clip.belonging()
            && self.sights == other.sights
            && self.card == other.card
            && self.clip.is_led_like(&other.clip)
    }

    /// Вид клипа на экране без появления и ухода.
    pub(crate) fn shown_style_at(&self, project_time: Time) -> ClipStyle {
        self.clip.shown_style_at(project_time, &self.sights)
    }

    /// Концы линии, уехавшие за своими предметами.
    pub fn held_ends_at(&self, project_time: Time) -> HeldEnds {
        self.clip.held_ends_at(project_time, &self.sights)
    }

    /// Фигура, по которой стоят копии клипа.
    pub(crate) fn copies_guide_at(&self, project_time: Time) -> Option<Arc<Guide>> {
        SeenShape::for_copies(&self.clip, project_time, &self.sights)?.guide()
    }

    /// Кто из тел везёт эту фигуру.
    pub(crate) fn copies_lead_at(&self, project_time: Time) -> Option<GuideLead> {
        copies_lead_at(&self.clip, project_time, &self.sights)
    }

    pub fn crowd(&self) -> Crowd {
        self.clip.crowd()
    }

    /// Движения, которые идут по копиям клипа.
    pub(crate) fn copy_waves_at(&self, project_time: Time, copies: u32) -> Vec<CopyWave> {
        ruler::waves_at(&self.clip, project_time, &self.sights, copies, |_| true)
    }

    /// Рамка фигуры, которая облегает текст. `None` — у неё свой размер.
    pub fn fitted_area_at(&self, project_time: Time) -> Option<LaidArea> {
        ruler::fitted_area(&self.clip, project_time, &self.sights)
    }

    /// Вид картинки вместе со всеми движениями и предметом, за которым она едет.
    pub fn posed_look_at(&self, project_time: Time) -> PosedLook {
        self.clip.posed_look_at(project_time, &self.sights)
    }

    /// Движения клипа без ключей.
    pub fn motions(&self) -> &ClipMotions {
        self.clip.motions()
    }

    /// Движется ли клип одной картинкой. Титр двигает свои буквы, у слоя картинки нет.
    pub fn moves_as_picture(&self) -> bool {
        self.clip.motion_subject().is_some_and(Subject::is_picture)
    }

    /// Куда движения отклонили картинку от её места.
    pub fn pose_at(&self, project_time: Time) -> Pose {
        let subject = self.clip.motion_subject().unwrap_or(Subject::Picture);
        let local = self.local_time(project_time);
        let length = self.clip.duration();
        let actor = Actor::new(subject, self.project_frame()).among(self.clip.crowd());
        self.motions().pose_at(local, length, actor)
    }

    /// Насколько движение Draw нарисовало каждую из `parts` деталей.
    pub fn sketches_at(&self, project_time: Time, parts: usize) -> Vec<Sketch> {
        let local = self.local_time(project_time);
        self.motions()
            .sketches_at(local, self.clip.duration(), parts)
    }

    /// Чьей картинкой клип вырезан.
    pub fn matte(&self) -> Option<&Matte> {
        self.clip.matte()
    }

    /// Булавки, за которыми картинка гнётся. `None` — их нет.
    pub fn pins(&self) -> Option<&Pins> {
        self.clip.pins().filter(|pins| !pins.is_empty())
    }

    /// Копии клипа. `None` — он один.
    pub fn copies(&self) -> Option<&Copies> {
        self.clip.copies()
    }

    /// Физика клипа. `None` — он в ней не участвует.
    pub fn physics(&self) -> Option<&Physics> {
        self.clip.physics()
    }

    /// Верёвка, пружина. `None` — клип не держит других.
    pub fn tether(&self) -> Option<LinkKind> {
        self.clip.tether()
    }

    /// Гнётся ли сама картинка клипа.
    pub(crate) fn is_limp(&self) -> bool {
        self.clip.is_limp()
    }

    /// Бьётся ли клип на осколки.
    pub(crate) fn is_brittle(&self) -> bool {
        self.clip.is_brittle()
    }

    pub(crate) fn is_cloth(&self) -> bool {
        let role = self.clip.physics().map(Physics::role);
        role == Some(PhysicsRole::Cloth)
    }

    /// Отпустили ли клип к этому моменту.
    pub(crate) fn is_let_go_at(&self, at: Time) -> bool {
        self.clip.is_let_go_at(at)
    }

    /// Едет ли клип за другим: тогда вместе с ним и падает.
    pub(crate) fn belongs_to_another(&self) -> bool {
        self.clip.belonging().is_some()
    }

    /// Поза клипа, которого уже отпустили. `None` — расчёта нет.
    pub(crate) fn posture_at(&self, at: Time) -> Option<Posed> {
        stage_of(&self.sights.bodies()?)?.posture_at(self.id(), at, None)
    }

    /// Где в видеопамяти крупинки вещества. `None` — клип не вещество, или его ещё нет.
    pub(crate) fn flow_at(&self, at: Time) -> Option<MatterFlow> {
        stage_of(&self.sights.bodies()?)?.flow_at(self.id(), at)
    }

    /// Где в видеопамяти дым клипа. `None` — клип не дым, или его ещё нет.
    pub(crate) fn smoke_at(&self, at: Time) -> Option<GasFlow> {
        stage_of(&self.sights.bodies()?)?.smoke_at(self.id(), at)
    }

    /// Где в видеопамяти вода ряби `effect`. `None` — её ещё нет.
    pub(crate) fn waves_at(&self, effect: EffectId, at: Time) -> Option<WaveFlow> {
        stage_of(&self.sights.bodies()?)?.waves_at((self.id(), effect), at)
    }

    /// Что веществу нужно от этого предмета.
    pub(crate) fn part_for(&self, from: ComesFrom) -> Part {
        Part::of(&self.clip, from)
    }

    pub(crate) fn is_matter(&self) -> bool {
        self.clip.is_matter()
    }

    /// См. [`line_posture_at`].
    pub(crate) fn line_posture_at(&self, at: Time) -> Option<Posed> {
        line_posture_at(&self.clip, at, &self.sights)
    }

    /// См. [`carrier_posture_at`].
    pub(crate) fn carrier_posture_at(&self, at: Time) -> Option<Posed> {
        carrier_posture_at(&self.clip, at, &self.sights)
    }

    /// Распадается ли титр на тела.
    pub fn falls_apart(&self) -> bool {
        self.clip.falls_apart()
    }

    /// На что распадается тело клипа. `None` — тела у него нет.
    pub fn body_pieces(&self) -> Option<Pieces> {
        self.clip.body_pieces()
    }

    /// Момент монтажа, к которому клип весь появился.
    pub(crate) fn settled_at(&self) -> Time {
        let shown = self.clip.edge_motion(Edge::In).ticks();
        Time::from_ticks(self.timeline().start().ticks() + shown)
    }

    /// Момент монтажа, с которого клип ведёт физика. `None` — он не падает.
    pub fn released_at(&self) -> Option<Time> {
        self.clip.released_at()
    }

    /// Удары этих клипов за время `within`. Ждёт расчёт, если он ещё не дошёл.
    pub(crate) fn strikes_of(&self, clips: &[ClipId], within: TimeRange) -> Vec<Strike> {
        let bodies = self.sights.bodies();
        let bodies = bodies.into_iter();
        bodies
            .flat_map(|bodies| {
                let clips = clips.iter();
                clips
                    .flat_map(|clip| bodies.strikes_of(*clip, within))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Собственные удары клипа, сколько их уже посчитано.
    pub(crate) fn known_strikes(&self) -> Vec<Strike> {
        let bodies = self.sights.bodies();
        let bodies = bodies.map(|bodies| bodies.unhurried());
        bodies.map_or_else(Vec::new, |own| own.strikes_of(self.id(), self.timeline()))
    }

    /// Файлы, от чьего пути камеры зависит место клипа: его собственный и тех, по кому он это место находит.
    pub(crate) fn films_of_place(&self) -> impl Iterator<Item = MediaId> + '_ {
        let own = self.clip.media_source().into_iter();
        own.chain(self.sights.sources_around())
    }

    /// Ради него ли считают физику монтажа: он падает, льётся или рябит.
    pub(crate) fn runs_physics(&self) -> bool {
        self.clip.runs_physics()
    }

    /// Досчитано ли падение клипа не до конца.
    pub(crate) fn is_still_falling(&self) -> bool {
        let bodies = self.sights.bodies();
        bodies.is_some_and(|bodies| !bodies.is_ready_until(self.timeline().end()))
    }

    /// Расчёт физики монтажа, в котором клип стоит. `None` — там никто не падает.
    pub(crate) fn bodies(&self) -> Option<Arc<dyn Bodies>> {
        self.sights.bodies()
    }

    /// То же, если без него клип не поставить на место: падает он сам или то, за чем он едет.
    pub(crate) fn leans_on(&self) -> Option<Arc<dyn Bodies>> {
        self.sights.leans_on()
    }

    /// Край фигуры вместе с обводкой, от середины клипа. `None` — он показывает не фигуру.
    pub(crate) fn silhouette_at(&self, project_time: Time) -> Option<Vec<Vec<[f32; 2]>>> {
        ruler::silhouette_of(&self.clip, project_time, &self.sights)
    }

    /// Показывает ли `next` то же самое сразу после этого клипа: так стоят половины разрезанного.
    pub(crate) fn goes_on_in(&self, next: &Self) -> bool {
        // Момент отпускания у половин свой: он отсчитан от начала каждой.
        let values = |clip: &Self| {
            let mut values = clip.physics()?.values().clone();
            values.remove(&PhysicsKnob::StartTime.id());
            Some(values)
        };
        self.timeline().end() == next.timeline().start()
            && self.content() == next.content()
            && values(self) == values(next)
    }

    /// Чем клип перекрасил свою графику. `None` — он не составной.
    pub fn repaint(&self) -> Option<&Repaint> {
        self.clip.repaint()
    }

    /// Где стоят буквы титра, пока его ручки не тронуты.
    pub(crate) fn letters_area(&self, project_time: Time) -> Option<LaidArea> {
        ruler::letters_area(&self.clip, project_time, self.project_frame())
    }

    pub fn project_frame(&self) -> FrameSize {
        self.sights.frame()
    }

    /// Как поставленная картинка ложится на поверхность предмета.
    pub fn laid_at(&self, project_time: Time) -> Projection {
        self.clip.laid_at(project_time, &self.sights)
    }

    /// Поверхность, перед которой кто-то может пройти и закрыть клип.
    pub fn surface_to_watch(&self) -> Option<WatchedSurface> {
        self.clip.surface_to_watch(&self.sights)
    }

    /// Эта поверхность на экране.
    pub fn watched_at(&self, project_time: Time) -> Option<WatchedSight> {
        self.clip.carry_at(project_time, &self.sights)?.watched()
    }

    /// Вид маски на экране, вместе с движением за предметом.
    pub fn shown_mask_at(&self, mask: &Mask, project_time: Time) -> MaskLook {
        self.clip.shown_mask_at(mask, project_time, &self.sights)
    }

    /// Делегируем единственному evaluator модели; Hold/Linear не копируются.
    pub fn evaluated_style_at(&self, project_time: Time) -> ClipStyle {
        self.clip.evaluated_style_at(project_time)
    }
}
