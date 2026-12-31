//! Рисунки прослушанного: волна файла и инструмента для таймлайна и карточек.
//!
//! Час звука весит мегабайты, а файлов в проекте бывают тысячи, поэтому помнят не всё. Забывают то, чего давно не рисовали, а того, что на экране, не забывают
//! никогда: иначе его слушали бы заново по кругу.
use crate::{media::payload::Waveform, model::ear::SoundKey};
use std::{collections::HashMap, sync::Arc};

/// Сколько волн файлов помнить. Не настройка: это предел памяти, а забытое слушают заново, когда оно снова на виду.
pub const FILES_KEPT: usize = 64;
/// То же для инструментов. Ноту ведут мышью, и каждый её шаг — другой звук, зато клипы с нотами коротки.
const PLAYED_KEPT: usize = 256;

/// Копия дешёвая: набор у копий общий, пока одну из них не поменяли.
#[derive(Debug, Clone, Default)]
pub(super) struct Waves {
    kept: Arc<HashMap<SoundKey, Kept>>,
    /// Который по счёту рисунок кладут.
    turn: u64,
    /// Сколько их было на экране, когда клали последний.
    shown: usize,
}

#[derive(Debug, Clone)]
struct Kept {
    wave: Arc<Waveform>,
    /// Когда его в последний раз рисовали.
    seen: u64,
}

impl Waves {
    pub(super) fn of(&self, sound: SoundKey) -> Option<&Waveform> {
        self.kept.get(&sound).map(|own| &*own.wave)
    }

    pub(super) fn draw(&mut self, sound: SoundKey, wave: Arc<Waveform>, shown: &[SoundKey]) {
        self.turn += 1;
        self.shown = shown.len();
        let seen = self.turn;
        let kept = Arc::make_mut(&mut self.kept);
        for sound in shown {
            if let Some(own) = kept.get_mut(sound) {
                own.seen = seen;
            }
        }
        kept.insert(sound, Kept { wave, seen });
        self.forget_extra();
    }

    /// Добавляет чужое. Набор могли взять давно, и то, что с тех пор забыли, снова уходит первым.
    pub(super) fn join(&mut self, other: &Self) {
        if Arc::ptr_eq(&self.kept, &other.kept) {
            return;
        }
        if other.turn > self.turn {
            (self.turn, self.shown) = (other.turn, other.shown);
        }
        let kept = Arc::make_mut(&mut self.kept);
        for (sound, own) in other.kept.iter() {
            let is_newer = kept.get(sound).is_none_or(|had| had.seen < own.seen);
            if is_newer {
                kept.insert(*sound, own.clone());
            }
        }
        self.forget_extra();
    }

    fn forget_extra(&mut self) {
        let is_file = |sound: &SoundKey| matches!(sound, SoundKey::File(_));
        for (files, limit) in [(true, FILES_KEPT), (false, PLAYED_KEPT)] {
            let own = self
                .kept
                .iter()
                .filter(|(sound, _)| is_file(sound) == files);
            let mut own: Vec<(u64, SoundKey)> =
                own.map(|(sound, own)| (own.seen, *sound)).collect();
            let extra = own.len().saturating_sub(limit.max(self.shown));
            if extra == 0 {
                continue;
            }
            own.sort_unstable_by_key(|(seen, _)| *seen);
            let kept = Arc::make_mut(&mut self.kept);
            for (_, sound) in own.into_iter().take(extra) {
                kept.remove(&sound);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    };
    use crate::test_support::DirectEdits as _;

    fn files(count: usize) -> Vec<SoundKey> {
        let mut project = Project::new(Default::default());
        let second = Time::from_ticks(TICKS_PER_SECOND);
        let mut add = |number: usize| {
            let streams = MediaStreams::only(MediaKind::Audio);
            let spec = MediaSourceSpec::new(&format!("{number}.wav"), streams, second);
            let media = project.add_source(spec).unwrap();
            project.media_source(media).unwrap().content_key().into()
        };
        (0..count).map(&mut add).collect()
    }

    fn wave() -> Arc<Waveform> {
        let second = Time::from_ticks(TICKS_PER_SECOND);
        let range = TimeRange::new(Time::ZERO, second).unwrap();
        Arc::new(Waveform::new(range, Vec::new()))
    }

    /// Прокрутили тысячу песен: помнят последние, а то, что с самого начала на экране, никуда не делось.
    #[test]
    fn what_is_on_the_screen_is_never_forgotten() {
        let files = files(1_000);
        let mut waves = Waves::default();
        for file in &files {
            waves.draw(*file, wave(), &files[..1]);
        }
        assert_eq!(waves.kept.len(), FILES_KEPT);
        assert!(waves.of(files[0]).is_some());
        assert!(waves.of(files[1]).is_none());
        assert!(waves.of(files[999]).is_some());
    }

    /// На экране больше, чем помнят обычно: иначе их слушали бы по кругу.
    #[test]
    fn a_crowded_screen_is_kept_whole() {
        let files = files(FILES_KEPT * 2);
        let mut waves = Waves::default();
        for file in &files {
            waves.draw(*file, wave(), &files);
        }
        assert!(files.iter().all(|file| waves.of(*file).is_some()));
        waves.draw(files[0], wave(), &files[..1]);
        assert_eq!(waves.kept.len(), FILES_KEPT, "экран опустел");
    }

    /// Баланс взял набор, минуту считал и вернул его: забытое за эту минуту памяти не раздувает, а новое цело.
    #[test]
    fn an_old_copy_brings_nothing_back() {
        let files = files(FILES_KEPT * 2);
        let mut waves = Waves::default();
        let (early, late) = files.split_at(FILES_KEPT);
        early.iter().for_each(|file| waves.draw(*file, wave(), &[]));
        let old = waves.clone();
        late.iter().for_each(|file| waves.draw(*file, wave(), &[]));
        waves.join(&old);
        assert_eq!(waves.kept.len(), FILES_KEPT);
        assert!(late.iter().all(|file| waves.of(*file).is_some()));
    }
}
