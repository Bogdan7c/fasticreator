//! Звук инструментов, послушанный отдельно от монтажа: волна для таймлайна и частоты для движений под звук.
//!
//! Слушают то, что инструмент сыграл сам, без обработок и громкости клипа, — как у файла слушают сам файл. Считает всегда
//! процессорный эталон с обычными настройками: окно и помощники обязаны услышать одно и то же до последнего разряда, иначе
//! кадр, посчитанный впрок, не сойдётся с показанным.
use super::{
    ears::{PEAKS_PER_SECOND, spectrum_of},
    plan::track::PlaybackClip,
    sound_graphs::{SoundChoices, SoundGraphs},
    timeline::{instrument_alone, to_media_range, to_project_time},
};
use crate::{
    media::payload::{Waveform, WaveformPeak},
    model::{
        ear::SoundSpectrum,
        project::{PlayedKey, Project},
        time::{Time, TimeRange},
    },
};
use media_engine::{analysis::listen_to_montage, error::EngineError, timeline::Timeline};
use std::sync::Arc;

/// Что слышно в клипе с инструментом. Время идёт от начала клипа.
#[derive(Clone, Debug)]
pub struct MadeSound {
    /// Огибающая того же вида, что у файла.
    pub waveform: Waveform,
    /// Сила частот: под неё двигаются клипы.
    pub spectrum: Arc<dyn SoundSpectrum>,
}

/// Слушает инструмент с приметой `key` из проекта под звуком. `None` — играть за него некому или нечего. На каждом куске у `should_stop` спрашивают, не пора ли
/// бросить, и говорят, сколько уже прослушано.
pub fn listen(
    project: &Project,
    key: PlayedKey,
    should_stop: impl Fn(Time) -> bool,
) -> Result<Option<MadeSound>, EngineError> {
    let graphs = SoundGraphs::on_processor(SoundChoices::default());
    let clip = project.player_of(key);
    let clip = clip.and_then(|(place, clip)| PlaybackClip::player_in(project, place, clip));
    let montage = clip.and_then(|clip| Some((instrument_alone(&clip, &graphs)?, clip.timeline())));
    montage
        .map(|(montage, within)| hear(&montage, within, should_stop))
        .transpose()
}

fn hear(
    montage: &Timeline,
    within: TimeRange,
    should_stop: impl Fn(Time) -> bool,
) -> Result<MadeSound, EngineError> {
    let range = to_media_range(within);
    let should_stop = |heard| should_stop(to_project_time(heard));
    let heard = listen_to_montage(montage, range, PEAKS_PER_SECOND, should_stop)?;
    let peaks = heard.sound.peaks.into_iter();
    let peaks = peaks.map(|peak| WaveformPeak::new(-peak, peak)).collect();
    let length = TimeRange::new(Time::ZERO, within.duration())
        .map_err(|error| EngineError::InvalidRequest(format!("{error:?}")))?;
    Ok(MadeSound {
        waveform: Waveform::new(length, peaks).with_loudness(heard.sound.loudness),
        spectrum: spectrum_of(Arc::new(heard.bands)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ears::hear_for_motions,
        model::knowledge::Knowledge,
        music_tests::{after, clip_named, opened},
    };
    use protocol::ObjectId;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;

    /// Барабан бьёт каждую секунду; клип начинается со второй.
    fn drums() -> Project {
        opened(json!([
            {"op": "instrument.place", "input": {"new": {
                "name": "Барабан", "sound": {"name": "drum"}, "values": {"decay": 0.2},
                "timeline": {"start": "2s", "end": "6s"},
                "plays": {"notes": {"length": "1s", "repeats": "round", "notes": [
                    {"from": "0.5s", "to": "0.6s", "pitch": 33}]}}}}}
        ]))
    }

    fn key_of(project: &Project) -> PlayedKey {
        let clip = project.clip(clip_named(project, "Барабан")).unwrap();
        project.played_key(clip).unwrap()
    }

    #[test]
    fn the_wave_rises_where_the_notes_are() {
        let project = drums();
        let sound = listen(&project, key_of(&project), |_| false);
        let sound = sound.unwrap().unwrap();
        let peaks = sound.waveform.peaks();
        assert_eq!(peaks.len(), 4 * PEAKS_PER_SECOND as usize);
        assert_eq!(
            sound.waveform.range().duration(),
            Time::from_ticks(4 * crate::model::time::TICKS_PER_SECOND)
        );
        for second in 0..4 {
            let loudest = |from: usize, to: usize| {
                let own = &peaks[second * 100 + from..second * 100 + to];
                own.iter().map(WaveformPeak::max).fold(0.0, f32::max)
            };
            assert!(loudest(50, 60) > 0.2, "секунда {second}");
            assert!(loudest(30, 50) < 0.01, "секунда {second}");
        }
        let low = sound.spectrum.power_between(20.0, 150.0);
        assert!(low[52] > 100.0 * low[40].max(1e-9));
    }

    /// Клип сделали вдесятеро тише: примета у звука другая, и слушают его заново.
    #[test]
    fn a_quieter_knob_is_another_sound() {
        let first = drums();
        let key = key_of(&first);
        let clip = ObjectId::Clip(clip_named(&first, "Барабан").value()).to_string();
        let moved = json!([{"op": "key.set", "input": {
            "clip": clip, "knob": "instrument.level", "at": "0s", "value": 10}}]);
        let second = after(&first, moved);
        let other = key_of(&second);
        assert_ne!(key, other);
        assert!(
            listen(&second, key, |_| false).unwrap().is_none(),
            "прежнего звука больше нет"
        );
        let peak = |project: &Project, key| {
            let sound = listen(project, key, |_| false).unwrap().unwrap();
            let peaks = sound.waveform.peaks().iter();
            peaks.map(WaveformPeak::max).fold(0.0, f32::max)
        };
        assert!(peak(&second, other) < 0.5 * peak(&first, key));
        let stopped = listen(&first, key, |_| true);
        assert!(matches!(stopped, Err(EngineError::Cancelled)));
    }

    /// Помощник слышит инструмент сам и слышит то же, что окно: под удар титр прыгает и у него.
    #[test]
    fn a_helper_hears_the_instruments_of_the_project() {
        let project = after(
            &drums(),
            json!([
                {"op": "clip.connect", "as": "title", "input": {"new": {
                    "name": "Титр", "content": {"shape": {"kind": "ellipse"}},
                    "timeline": {"start": "0s", "end": "6s"}}}},
                {"op": "motion.add", "input": {"clip": {"$created": "title"}, "motion": {"cycle": {
                    "kind": "pulse", "unit": "whole", "strength": 100, "period": "1s",
                    "ear": {"low": 20, "high": 150, "hears": "loudness", "quiet": 10, "fade": "0.3s"}}}}},
            ]),
        );
        let heard = hear_for_motions(project, &Knowledge::default(), &AtomicBool::new(false));
        let (project, knowledge) = heard.unwrap();
        assert!(knowledge.heard().knows(key_of(&project)));
        let clip = project.clip(clip_named(&project, "Титр")).unwrap();
        let grown = |at: f64| {
            let at = Time::try_from_secs_f64(at).unwrap();
            let poses = clip
                .motions()
                .poses_at(at, clip.duration(), clip.crowd(), |_| 1);
            poses[0].poses[0].scale
        };
        assert!(grown(2.52) > 105.0 && grown(3.52) > 105.0);
        assert!(grown(2.4) < 101.0 && grown(1.0) == 100.0);
    }
}
