//! Стартовый проект стенда. Видеофайла в нём нет: фигуру и надпись рисует любая видеокарта, а звук идёт из настоящего файла с
//! тоном. Каждый исполнитель читает один и тот же файл, поэтому номера объектов у всех одни.
use super::{speaker::Op, stand::prepared, *};
use crate::model::{
    ids::MediaId,
    knowledge::Knowledge,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, MediaPlace, NewTrackPlace, Place, Speed, TrackKind},
    settings::FrameSize,
    shape::{Shape, ShapeKind},
};
use document::{editor::Basis, file_stamp::ContentMark};
use protocol::Command;
use serde_json::json;

/// Всё в стартовом проекте длится столько.
pub(super) const LENGTH: f64 = 4.0;
/// Имя файла тона: оно же подпись клипа на таймлайне.
pub(super) const TONE: &str = "stand-tone.wav";
/// Имя видеофайла.
pub(super) const STREET: &str = "stand-street.avi";
/// Предмет, за которым следят.
pub(super) const CAR: &str = "Car";
/// Текст надписи.
pub(super) const WORDS: &str = "Гость";

pub(super) struct Start {
    pub(super) project: Project,
    pub(super) shape: ClipId,
    pub(super) title: ClipId,
    pub(super) tone: ClipId,
    /// Файл тона: распознаватель называет услышанное по пути.
    pub(super) tone_file: std::path::PathBuf,
    /// Видео, если оно в проекте есть.
    pub(super) street: Option<MediaId>,
}

impl Start {
    /// Фигура, надпись над ней и тон под ними.
    pub(super) fn plain() -> Self {
        let tone_file = media_engine::test_support::media(
            TONE,
            "-f lavfi -i sine=frequency=440:duration=4:sample_rate=48000 -c:a pcm_s16le",
        );
        let range = TimeRange::new(Time::ZERO, seconds(LENGTH)).unwrap();
        let mut project = Project::new(Default::default());
        let below = project.add_track(TrackKind::Text, "T1");
        let shape = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        let shape = project.add_clip(below, shape).unwrap();
        let above = project.add_track(TrackKind::Text, "T2");
        let title = ClipSpec::text(WORDS, WORDS, range);
        let title = project.add_clip(above, title).unwrap();
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new(TONE, streams, range.end());
        let source = source.with_path(tone_file.to_str().unwrap());
        // Как и у всякого взятого файла: что в нём лежит, проект уже знает.
        let source = source.with_mark(ContentMark::at(&tone_file));
        let source = project.add_source(source).unwrap();
        let sound = ClipSpec::media(TONE, source, range, Time::ZERO, Speed::NORMAL)
            .with_stream(MediaKind::Audio);
        let bottom = MediaPlace::NewTrack(NewTrackPlace::Bottom);
        project.insert_media(sound, bottom).unwrap();
        let tone = project.tracks().iter().flat_map(|track| track.clips());
        let tone = tone
            .filter(|clip| clip.id() != shape && clip.id() != title)
            .map(|clip| clip.id())
            .next()
            .unwrap();
        Self {
            project,
            shape,
            title,
            tone,
            tone_file,
            street: None,
        }
    }

    /// Тот же проект, где с третьей секунды под фигурой идёт видео. Такое декодирует процессор: кадры с ним сверяют и там, где видеокарта программная.
    pub(super) fn with_street() -> Self {
        Self::with_street_seen_as(ContentMark::at(&street_file()))
    }

    /// То же, но проект помнит в этом файле вот такое содержимое.
    fn with_street_seen_as(content: Option<ContentMark>) -> Self {
        let mut start = Self::plain();
        let file = street_file();
        let half = TimeRange::new(seconds(LENGTH / 2.0), seconds(LENGTH)).unwrap();
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new(STREET, streams, seconds(LENGTH / 2.0));
        let source = source.with_video_frame_size(FrameSize::new(640, 360).unwrap());
        let source = source.with_path(file.to_str().unwrap());
        let source = source.with_mark(content);
        let source = start.project.add_source(source).unwrap();
        let clip = ClipSpec::media(STREET, source, half, Time::ZERO, Speed::NORMAL);
        let track = start.project.add_track(TrackKind::Video, "V1");
        start.project.add_clip(track, clip).unwrap();
        start.street = Some(source);
        start
    }

    /// В том же видео известна машина. Полсекунды её не видно: с первой секунды файла, а это третья секунда монтажа.
    pub(super) fn with_a_lost_car() -> Self {
        Self::with_street().with_a_car()
    }

    /// Та же машина, но нашли её в прежнем видео: с тех пор его подменили другим той же длины и с теми же потоками.
    pub(super) fn with_a_car_from_the_former_video() -> Self {
        let former = Self::with_street_seen_as(Some(former_content()));
        former.with_a_car().with_the_file_replaced()
    }

    /// Файл на диске уже другой, и проект об этом узнал.
    fn with_the_file_replaced(self) -> Self {
        let now = ContentMark::at(&street_file()).expect("видео");
        let file = json!({
            "has_video": true,
            "duration": format!("{}s", LENGTH / 2.0),
            "frame_size": { "width": 640, "height": 360 },
            "content": now.to_string(),
        });
        let media = format!("media:{}", self.street.expect("видео").value());
        self.edited_while_closed(&[("media.renew", json!({ "media": media, "file": file }))])
    }

    fn with_a_car(self) -> Self {
        let start = self;
        let street = start.street.expect("видео");
        let point = |frame: u32| {
            json!({
                "from": format!("{frame}/30s"),
                "pose": { "place": { "x": 0.0, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
                "surface": [
                    { "x": -0.125, "y": -0.0625 },
                    { "x": 0.125, "y": -0.0625 },
                    { "x": 0.125, "y": 0.0625 },
                    { "x": -0.125, "y": 0.0625 },
                ],
                "is_surface_sure": true,
                "trust": if (30..45).contains(&frame) { "hidden" } else { "sure" },
            })
        };
        let car = json!({
            "name": CAR,
            "source": format!("media:{}", street.value()),
            "drawn_at": "0s",
            "outline": {
                "center": { "x": 0.0, "y": 0.0 },
                "size": { "x": 0.25, "y": 0.125 },
                "rotation": 0.0,
            },
            "path": (0..60).map(point).collect::<Vec<_>>(),
        });
        start.edited_while_closed(&[("tracking.add", json!({ "object": car, "at": "2s" }))])
    }

    /// Клип с этим видео.
    pub(super) fn street_clip(&self) -> ClipId {
        let mut clips = self.project.tracks().iter().flat_map(|track| track.clips());
        let street = clips.find(|clip| clip.media_source() == self.street);
        street.expect("клип видео").id()
    }

    /// На том же видео щелчком отмечен предмет, который надо вырезать.
    pub(super) fn with_a_shown_object() -> Self {
        Self::with_street().showing_an_object()
    }

    /// Тот же предмет, но отметили его на прежнем видео.
    pub(super) fn with_an_object_from_the_former_video() -> Self {
        let former = Self::with_street_seen_as(Some(former_content()));
        former.showing_an_object().with_the_file_replaced()
    }

    fn showing_an_object(self) -> Self {
        let start = self;
        let street = start.street_clip();
        let mask = json!({
            "shape": "object",
            "object": { "shown_at": "0s", "clues": [{ "at": [0.5, 0.5], "side": "object" }] },
        });
        let add = json!({ "clip": id(street), "owner": "clip", "mask": mask });
        start.edited_while_closed(&[("mask.add", add)])
    }

    /// Вырезанный предмет и клип, на котором он отмечен.
    pub(super) fn shown_object(&self) -> (ClipId, crate::model::ids::MaskId) {
        let mut clips = self.project.tracks().iter().flat_map(|track| track.clips());
        let found = clips.find_map(|clip| {
            let mut masks = clip.all_masks().map(|(_, mask)| mask);
            let mask = masks.find(|mask| mask.object().is_some())?;
            Some((clip.id(), mask.id()))
        });
        found.expect("отмеченный предмет")
    }

    /// Номер дорожки клипа таким, каким её называют в просьбах.
    pub(super) fn track_of(&self, clip: ClipId) -> String {
        let mut tracks = self.project.tracks().iter();
        let own = tracks.find(|track| track.clips().iter().any(|held| held.id() == clip));
        format!("track:{}", own.expect("клип на дорожке").id().value())
    }

    /// Единственная графика проекта: как её называют в просьбах и как она подписана.
    pub(super) fn compound(&self) -> (String, String) {
        let (graphic, name, _) = self.compound_with_clip();
        (graphic, name)
    }

    /// То же и клип, который её показывает.
    pub(super) fn compound_with_clip(&self) -> (String, String, ClipId) {
        let entry = self.project.compounds().iter().next().expect("графика");
        let mut clips = self.project.tracks().iter().flat_map(|track| track.clips());
        let shown = clips.find(|clip| clip.compound() == Some(entry.id()));
        let graphic = format!("compound:{}", entry.id().value());
        (
            graphic,
            entry.name().to_owned(),
            shown.expect("клип графики").id(),
        )
    }

    /// Правки, пока проект нигде не открыт. Служб рядом нет, и файлов никто не сверяет: иначе проект, который помнит прежнее видео, исправили бы раньше, чем в нём что-нибудь нашли.
    fn edited_while_closed(mut self, commands: &[Op]) -> Self {
        let commands = commands.iter().map(|(op, input)| Command {
            op: (*op).to_owned(),
            input: input.clone(),
            created_as: None,
        });
        let knowledge = Knowledge::default();
        let stage = operations::Stage {
            snapshot: &self.project,
            place: Place::MAIN,
            variant: VariantId::MAIN,
            basis: Basis::Final(&knowledge),
        };
        let done = operations::perform(stage, &commands.collect::<Vec<_>>());
        self.project = done.expect("правка языка").document;
        self
    }

    /// Тот же проект после этих операций языка. Исполняет их ядро без окна: стартовый проект не строят тем, что проверяют.
    pub(super) fn prepared(mut self, commands: &[Op]) -> Self {
        self.project = prepared(self.project, commands);
        self
    }
}

fn street_file() -> std::path::PathBuf {
    media_engine::test_support::media(
        STREET,
        "-f lavfi -i testsrc2=s=640x360:r=30:d=2 -c:v ffv1 -pix_fmt yuv420p",
    )
}

/// Содержимое видео, которого на диске больше нет.
fn former_content() -> ContentMark {
    format!("10-{:032x}", 1).parse().expect("примета")
}

/// Номер клипа таким, каким его называют в просьбах.
pub(super) fn id(clip: ClipId) -> String {
    format!("clip:{}", clip.value())
}
