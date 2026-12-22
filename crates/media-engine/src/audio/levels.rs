//! Показания индикаторов: насколько громко звучат дорожки и общий выход.

/// Пиковый уровень левого и правого каналов; 1 — предел цифрового звука.
pub type Peaks = [f32; 2];

/// Громкость одного куска звука.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundLevels {
    /// Общий звук после лимитера: то, что уходит в колонки и в файл.
    pub output: Peaks,
    /// На сколько децибел лимитер убавил самое громкое место; 0 — перегруза не было.
    pub reduction_db: f32,
    pub loudness: Loudness,
    /// Дорожки после их громкости и баланса. Молчавших в этом куске здесь нет.
    pub tracks: Vec<TrackLevel>,
}

/// Громкость общего выхода на слух, в LUFS. `None` — звука ещё мало или он не слышен.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loudness {
    /// Последние три секунды.
    pub short_term: Option<f64>,
    /// Всё, что прозвучало с начала непрерывной игры, без пауз.
    pub integrated: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackLevel {
    pub track: u64,
    pub peaks: Peaks,
}

impl SoundLevels {
    /// Присоединяет показания соседнего куска: пик не теряется, сколько бы кусков ни прошло
    /// между двумя взглядами на индикатор.
    pub(crate) fn merge(&mut self, other: &Self) {
        raise(&mut self.output, other.output);
        self.reduction_db = self.reduction_db.max(other.reduction_db);
        // Измеритель сам помнит прошлое: верно последнее показание.
        self.loudness = other.loudness;
        for level in &other.tracks {
            self.raise_track(level.track, level.peaks);
        }
    }

    pub(super) fn raise_track(&mut self, track: u64, peaks: Peaks) {
        match self.tracks.iter_mut().find(|level| level.track == track) {
            Some(level) => raise(&mut level.peaks, peaks),
            None => self.tracks.push(TrackLevel { track, peaks }),
        }
    }
}

pub(super) fn raise(peaks: &mut Peaks, others: Peaks) {
    for (peak, other) in peaks.iter_mut().zip(others) {
        *peak = peak.max(other);
    }
}

/// Пики куска, где отсчёты всех каналов идут вперемежку. Одноканальный звук показан дважды:
/// он и слышен в обеих колонках.
pub(super) fn peaks_of(samples: &[f32], channels: usize) -> Peaks {
    let mut peaks = Peaks::default();
    for frame in samples.chunks_exact(channels) {
        for (channel, peak) in peaks.iter_mut().enumerate() {
            *peak = peak.max(frame[channel.min(channels - 1)].abs());
        }
    }
    peaks
}
