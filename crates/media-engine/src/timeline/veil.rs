//! Накидка в описании монтажа: какая поверхность нужна и в каком кадре файла она где стоит. Самих
//! вычислений здесь нет, ими занят [`crate::veils`].
use super::{Material, Timeline, VisualContent};
use crate::{fingerprint::Fingerprint, time::MediaTime};
use color::Profile;
use projection::Quad;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Папка, где лежат готовые накидки. Копия дешёвая.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VeilShelf(Arc<Path>);

impl VeilShelf {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder.into())
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }
}

/// Поверхность в одном кадре файла.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VeilFrame {
    /// С какого момента файла виден этот кадр.
    pub from: MediaTime,
    /// Углы. Единица длины — ширина картинки, ноль — её середина, y растёт вниз.
    pub surface: Quad,
    /// Поверхность видна и стоит верно: по таким кадрам узнают, какая она сама по себе.
    pub is_sure: bool,
}

/// Что закрывает поверхность: рука, прохожий, ветка. Клип, который на ней лежит, под ними не виден.
#[derive(Clone, Debug, PartialEq)]
pub struct Veil {
    pub source: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Кадры по порядку.
    pub frames: Arc<[VeilFrame]>,
    pub shelf: VeilShelf,
}

impl Veil {
    /// Чем одна накидка отличается от другой, если файл тот же: по нему её узнают, не ходя на диск.
    pub fn print(&self) -> u64 {
        let mut print = Fingerprint::default();
        print.add(self.source.as_os_str().as_encoded_bytes());
        self.add_shape(&mut print);
        print.number()
    }

    /// Всё, что меняет накидку, кроме самого файла.
    pub(crate) fn add_shape(&self, print: &mut Fingerprint) {
        print.add(format!("{:?}", self.profile).as_bytes());
        for frame in self.frames.iter() {
            print.add(&frame.from.ticks().to_le_bytes());
            for side in frame.surface.0.as_flattened() {
                print.add(&side.to_le_bytes());
            }
            print.add(&[u8::from(frame.is_sure)]);
        }
    }
}

/// Какой кадр накидки нужен и где в кадре проекта стоит её поверхность.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VeilSight {
    pub moment: MediaTime,
    /// Углы в пикселях проекта от середины кадра.
    pub on_frame: Quad,
    /// То, что проходит перед поверхностью, закрывает и клип.
    pub hides: bool,
    /// Клип перенимает смаз, мягкость и свет кадра.
    pub settles: bool,
}

/// Накидка, которую ждёт клип.
#[derive(Clone, Debug, PartialEq)]
pub struct VeilNeed {
    pub clip: u64,
    pub veil: Arc<Veil>,
}

impl Timeline {
    /// Все накидки монтажа вместе с составными клипами.
    pub fn veils_to_make(&self) -> Vec<VeilNeed> {
        let mut needs = Vec::new();
        self.collect_veils(&mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_veils(&self, seen: &mut HashSet<u64>, needs: &mut Vec<VeilNeed>) {
        for clip in self
            .drawn_tracks()
            .into_iter()
            .flat_map(|track| &track.clips)
        {
            // Один составной клип бывает показан много раз.
            if !seen.insert(clip.id) {
                continue;
            }
            if let Some(veil) = &clip.veil {
                let veil = veil.clone();
                needs.push(VeilNeed {
                    clip: clip.id,
                    veil,
                });
            }
            if let VisualContent::Media(segment) = &clip.content
                && let Material::Montage(inner) = &segment.material
            {
                inner.collect_veils(seen, needs);
            }
        }
    }
}
