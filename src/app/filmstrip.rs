//! Кадры для полосок на клипах таймлайна.
//!
//! Панель спрашивает кадры прямо во время рисования; недостающие запоминаются и после
//! отрисовки уходят движку. То, что уехало за край, отменяется. Кадры живут в видеопамяти.
use super::{
    EditorApp,
    library_media::{LibraryMediaPresentation, resolved_media_source, thumbnail_request_size},
    presentation::{Picture, PictureLoader},
};
use crate::model::ids::{ClipId, MediaId, TrackId};
use crate::{
    engine::{automation::SoundAutomation, to_media_time},
    media::{FramePicture, MediaIntent, RequestId, SubmitError, payload::Waveform},
    model::{
        media::{MediaContentKey, PictureKey},
        sound_care::SoundRole,
        time::Time,
    },
    ui::timeline::ClipVisuals,
};
use egui::load::SizedTexture;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
};

/// Несколько экранов полосок; кадр 160×90 занимает 57 КБ, весь запас — около 30 МБ.
const FRAME_CAPACITY: usize = 512;
/// Длинная сторона кадра полоски: дорожка вдвое ниже карточки библиотеки.
const FRAME_LONG_EDGE: u32 = 160;
/// Столько кадров рисуется одновременно: очередь остаётся короткой, и при прокрутке
/// движок быстро переходит к тому, что видно сейчас.
const PENDING_LIMIT: usize = 6;

type FrameKey = (PictureKey, Time);

struct StoredFrame {
    picture: Picture,
    used: Cell<u64>,
}

pub(super) struct Filmstrips {
    loader: PictureLoader,
    /// Порядок ключей «файл, время» даёт быстрый поиск ближайшего кадра.
    frames: BTreeMap<FrameKey, StoredFrame>,
    clock: Cell<u64>,
    pending: HashMap<RequestId, FrameKey>,
    /// Файлы, из которых кадры не читаются: второй раз не спрашиваем.
    broken: HashSet<PictureKey>,
    /// Чего не хватило последней отрисовке, слева направо.
    wanted_frames: RefCell<Vec<FrameKey>>,
    wanted_waveforms: RefCell<Vec<MediaContentKey>>,
}

impl Filmstrips {
    pub(super) fn new(loader: PictureLoader) -> Self {
        Self {
            loader,
            frames: BTreeMap::new(),
            clock: Cell::default(),
            pending: HashMap::new(),
            broken: HashSet::new(),
            wanted_frames: RefCell::default(),
            wanted_waveforms: RefCell::default(),
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::new(self.loader.clone());
    }

    #[cfg(test)]
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Волны, которые ждёт таймлайн. Ими владеет кэш библиотеки: файл разбирается один раз.
    pub(super) fn take_wanted_waveforms(&mut self) -> Vec<MediaContentKey> {
        std::mem::take(self.wanted_waveforms.get_mut())
    }

    fn touch(&self, frame: &StoredFrame) {
        self.clock.set(self.clock.get() + 1);
        frame.used.set(self.clock.get());
    }

    fn lookup(&self, key: FrameKey) -> Option<SizedTexture> {
        let (content, _) = key;
        if let Some(frame) = self.frames.get(&key) {
            self.touch(frame);
            return Some(frame.picture.texture());
        }
        if !self.broken.contains(&content) {
            self.wanted_frames.borrow_mut().push(key);
        }
        let same_file = |found: Option<(&FrameKey, &StoredFrame)>| {
            found
                .filter(|((other, _), _)| *other == content)
                .map(|(_, frame)| frame.picture.texture())
        };
        same_file(self.frames.range(..key).next_back())
            .or_else(|| same_file(self.frames.range(key..).next()))
    }

    fn accept(&mut self, context: &egui::Context, key: FrameKey, frame: &FramePicture) {
        let Some(picture) = self.loader.load(context, frame) else {
            return;
        };
        let stored = StoredFrame {
            picture,
            used: Cell::default(),
        };
        self.touch(&stored);
        self.frames.insert(key, stored);
        while self.frames.len() > FRAME_CAPACITY {
            let oldest = self
                .frames
                .iter()
                .min_by_key(|(_, frame)| frame.used.get())
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else { break };
            self.frames.remove(&oldest);
        }
    }

    #[cfg(test)]
    pub(super) fn frame_count(&self) -> usize {
        self.frames.len()
    }
}

/// Взгляд таймлайна на оба кэша.
pub(super) struct TimelineVisuals<'a> {
    pub(super) filmstrips: &'a Filmstrips,
    pub(super) library: &'a LibraryMediaPresentation,
    /// Источники, файлы которых не найдены.
    pub(super) missing: &'a [MediaId],
    pub(super) automation: &'a SoundAutomation,
}

impl ClipVisuals for TimelineVisuals<'_> {
    fn frame(&self, picture: PictureKey, at: Time) -> Option<SizedTexture> {
        self.filmstrips.lookup((picture, at))
    }

    fn waveform(&self, content: MediaContentKey) -> Option<&Waveform> {
        // Запоминаем и готовые: уже видимую волну нельзя отменить как ушедшую из вида.
        self.filmstrips.wanted_waveforms.borrow_mut().push(content);
        self.library.waveform(content)
    }

    fn is_missing(&self, media: MediaId) -> bool {
        self.missing.contains(&media)
    }

    fn levelling(&self, clip: ClipId, local: Time) -> f32 {
        let curve = self.automation.levelling(clip);
        curve.gain_at(to_media_time(local))
    }

    fn ducking(&self, track: TrackId, at: Time) -> f32 {
        self.automation.ducking(track).gain_at(to_media_time(at))
    }

    fn role(&self, track: TrackId) -> Option<SoundRole> {
        self.automation.role(track)
    }
}

impl EditorApp {
    /// Отменяет ушедшее из вида и просит недостающие кадры. Вызывается после панелей.
    pub(super) fn sync_filmstrips(&mut self) {
        let wanted = std::mem::take(self.filmstrips.wanted_frames.get_mut());
        let visible: HashSet<FrameKey> = wanted.iter().copied().collect();
        let media = &mut self.media;
        let clock = self.media_clock;
        self.filmstrips.pending.retain(|request, key| {
            // Отказ в отмене значит, что ответ уже в пути: его примем как обычно.
            visible.contains(key) || media.cancel_out_of_view(*request, clock).is_err()
        });
        let document = self.controller.document();
        let offline = self.save.unresolved_sources();
        // Ради одного кадрика декодер проходит до секунды файла, и при проигрывании это время нужно
        // самому монтажу. Полоски ждут совсем, если кадры уже теряются.
        let limit = match (self.playback.is_running(), self.state.dropped_frames) {
            (false, _) => PENDING_LIMIT,
            (true, 0) => 1,
            (true, _) => 0,
        };
        for key in wanted {
            if self.filmstrips.pending.len() >= limit {
                break;
            }
            let (content, at) = key;
            if self.filmstrips.pending.values().any(|other| *other == key)
                || offline.contains(&content.media())
            {
                continue;
            }
            let Some(source) = document
                .media_source(content.media())
                .filter(|source| source.picture_key() == content)
            else {
                continue;
            };
            let frame_size = source
                .frame_size()
                .unwrap_or(document.settings().frame_size());
            let intent = MediaIntent::Thumbnail {
                source: resolved_media_source(source),
                at,
                size: thumbnail_request_size(frame_size, FRAME_LONG_EDGE),
            };
            match self.media.submit(intent, self.media_clock) {
                Ok(request) => {
                    self.filmstrips.pending.insert(request, key);
                }
                // Место освободится после ответов: следующий кадр повторит просьбу.
                Err(SubmitError::QueueFull { .. }) => break,
                Err(SubmitError::Unsupported(_)) => {
                    self.filmstrips.broken.insert(content);
                }
            }
        }
    }

    /// `Some` возвращает кадр, который полоскам не принадлежит.
    pub(super) fn follow_filmstrip_frame(
        &mut self,
        context: &egui::Context,
        request: RequestId,
        frame: FramePicture,
    ) -> Option<FramePicture> {
        let Some(key) = self.filmstrips.pending.remove(&request) else {
            return Some(frame);
        };
        self.filmstrips.accept(context, key, &frame);
        None
    }

    /// Отказ движка: полоска остаётся без кадров, причину показывает превью.
    pub(super) fn follow_filmstrip_failure(&mut self, request: RequestId) -> bool {
        let Some((content, _)) = self.filmstrips.pending.remove(&request) else {
            return false;
        };
        self.filmstrips.broken.insert(content);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        app::{
            EditorApp,
            tests::{raw_input, run_frame},
        },
        config::AppConfig,
        media::{
            MediaService, MockMediaProvider, MockScenario, capability::MediaFeature,
            event::MediaFailure, mock::MockOutcome,
        },
    };

    fn painted_strip(app: &mut EditorApp, context: &egui::Context, time: f64) -> usize {
        let mut output = context.run_ui(raw_input(Vec::new(), time), |ui| app.compose(ui));
        output.textures_delta.clear();
        let textures: Vec<_> = app
            .filmstrips
            .frames
            .values()
            .map(|frame| frame.picture.texture().id)
            .collect();
        output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::Shape::Mesh(mesh) if textures.contains(&mesh.texture_id))
            })
            .count()
    }

    #[test]
    fn clips_fill_with_frames_and_then_stay_idle() {
        let mut app = EditorApp::for_tests(AppConfig::default());
        let context = egui::Context::default();
        for step in 0..60 {
            painted_strip(&mut app, &context, f64::from(step));
        }
        assert!(painted_strip(&mut app, &context, 61.0) > 5);
        assert!(!app.filmstrips.has_pending());
        let submitted = app.media.statistics().submitted();
        painted_strip(&mut app, &context, 62.0);
        assert_eq!(app.media.statistics().submitted(), submitted);
    }

    #[test]
    fn broken_file_is_asked_once_and_does_not_shout() {
        let mut app = EditorApp::for_tests(AppConfig::default());
        app.media = MediaService::new(Box::new(MockMediaProvider::new(
            MockScenario::default().with_outcome(
                MediaFeature::Thumbnails,
                MockOutcome::Failed(MediaFailure::DecodeFailed),
            ),
        )));
        let context = egui::Context::default();
        for step in 0..10 {
            run_frame(&context, &mut app, Vec::new(), f64::from(step));
        }
        let submitted = app.media.statistics().submitted();
        run_frame(&context, &mut app, Vec::new(), 11.0);
        assert_eq!(app.media.statistics().submitted(), submitted);
        assert_eq!(app.filmstrips.frame_count(), 0);
        assert_eq!(app.state.last_notice, None);
    }

    #[test]
    fn frames_that_left_the_window_are_cancelled() {
        let mut app = EditorApp::for_tests(AppConfig::default());
        app.media = MediaService::new(Box::new(MockMediaProvider::new(
            MockScenario::default()
                .with_outcome(MediaFeature::Thumbnails, MockOutcome::PendingForever),
        )));
        let context = egui::Context::default();
        run_frame(&context, &mut app, Vec::new(), 0.0);
        assert!(app.filmstrips.has_pending());
        let clip = app.document().tracks()[2].clips()[0].id();
        app.apply_actions(vec![crate::editor::EditorAction::Command(
            crate::editor::EditorCommand::DeleteClips {
                clips: vec![clip],
                gap: crate::model::project::GapPolicy::Keep,
                links: crate::model::project::LinkPolicy::IgnoreLinks,
            },
        )]);
        run_frame(&context, &mut app, Vec::new(), 0.1);
        assert!(!app.filmstrips.has_pending());
    }
}
