//! Автоматика звука: кто на дорожке говорит, а кто играет, где музыка уступает речи и как
//! выровнять голос.
//!
//! Считается заново при каждой правке из монтажа и того, что услышано в файлах. В документ
//! кривые не попадают. Плеер, экспорт и таймлайн берут одни и те же.
mod hearing;
mod roles;
mod speech;
mod waves;

pub use hearing::{Hearing, hear_out, listen_to};
pub use roles::{Occupation, TrackRoles};
pub use waves::FILES_KEPT;

use super::plan::{MontagePlan, PlaybackPlan, track::PlaybackClip};
use super::timeline::{to_media_time, to_project_time};
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::{ClipMotion, TrackKind};
use crate::model::sound_care::SoundRole;
use hearing::Sources;
use media_engine::time::MediaTime;
use media_engine::timeline::{GainCurve, GainPoint};
use speech::Speech;
use std::collections::HashMap;

/// Кривые для каждой дорожки и каждого клипа, включая вложенные в составные: номера у них
/// не повторяются во всём документе.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundAutomation {
    roles: HashMap<TrackId, SoundRole>,
    /// Во времени монтажа, которому принадлежит дорожка.
    ducking: HashMap<TrackId, GainCurve>,
    /// Во времени от начала клипа.
    levelling: HashMap<ClipId, GainCurve>,
}

impl SoundAutomation {
    pub fn of(plan: &PlaybackPlan, hearing: &Hearing) -> Self {
        let sources = Sources::new(plan, hearing);
        let mut found = Self {
            roles: roles::of_every_track(plan, &sources),
            ..Self::default()
        };
        let mut speech = Speech::new(plan, &sources, &found.roles);
        for montage in plan.every_montage() {
            for track in montage.audio().tracks() {
                if track.mix().ducking.is_on() {
                    let curve = speech.ducking(montage, track);
                    found.ducking.insert(track.id(), curve);
                }
            }
        }
        for clip in plan.every_montage().flat_map(MontagePlan::clips) {
            if let Some(curve) = levelling(clip, &sources) {
                found.levelling.insert(clip.id(), curve);
            }
        }
        found
    }

    /// Чем занята дорожка. `None` — на ней ничего не звучит, и догадаться не по чему.
    pub fn role(&self, track: TrackId) -> Option<SoundRole> {
        self.roles.get(&track).copied()
    }

    pub fn ducking(&self, track: TrackId) -> GainCurve {
        self.ducking.get(&track).cloned().unwrap_or_default()
    }

    pub fn levelling(&self, clip: ClipId) -> GainCurve {
        self.levelling.get(&clip).cloned().unwrap_or_default()
    }

    /// Одинаково ли обе автоматики ведут громкость внутри этого монтажа.
    pub(super) fn sounds_same_in(&self, other: &Self, montage: &MontagePlan) -> bool {
        let mut tracks = montage.audio().tracks().iter();
        tracks.all(|track| self.ducking.get(&track.id()) == other.ducking.get(&track.id()))
            && montage
                .clips()
                .all(|clip| self.levelling.get(&clip.id()) == other.levelling.get(&clip.id()))
    }
}

/// Громкость, с которой звучит полностью выровненный голос. Ниже громкости готового ролика:
/// музыке и общему выходу остаётся место.
pub(crate) const VOICE_LUFS: f64 = -18.0;

/// Кривая, которая ровняет голос клипа. `None` — ровнять не просили или файл ещё не услышан.
fn levelling(clip: &PlaybackClip, sources: &Sources<'_>) -> Option<GainCurve> {
    let care = clip.voice_care();
    if !care.is_even_needed() || clip.motion() == ClipMotion::Hold {
        return None;
    }
    let curve = sources.heard(clip)?.levelling();
    let amount = care.evenness() / 100.0;
    let timeline = clip.timeline();
    let material = clip.source_range();
    let (first, last) = (
        to_media_time(material.start()),
        to_media_time(material.end()),
    );
    let points = curve.points();
    let from = points.partition_point(|point| point.at <= first);
    let to = points.partition_point(|point| point.at < last).max(from);
    // Края клипа добавлены отдельно: точки файла на них не попадают.
    let edges = [first, last].map(|at| (at, curve.db_at(at)));
    let inside = points[from..to].iter().map(|point| (point.at, point.db));
    let points = edges.into_iter().chain(inside).map(|(source, db)| {
        let shown = clip.timeline_time_of(to_project_time(source));
        GainPoint {
            at: to_media_time(shown).saturating_sub(to_media_time(timeline.start())),
            db: db * amount,
        }
    });
    Some(GainCurve::new(points.collect()))
}

/// Звуковые дорожки монтажа, которые слышно.
fn heard_tracks(montage: &MontagePlan) -> impl Iterator<Item = &super::plan::PlaybackTrack> {
    montage.audio().tracks().iter().filter(|track| {
        track.kind() == TrackKind::Audio
            && track.clips_are_heard()
            && !track.mix().volume.is_silent()
    })
}

/// Отрезок времени монтажа.
type Span = (MediaTime, MediaTime);

#[cfg(test)]
mod tests;
