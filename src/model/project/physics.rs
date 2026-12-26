//! Физика клипов: включить, выключить, поставить ручки, назвать тех, с кем тело сталкивается, и показать клип там,
//! куда его увёл расчёт.
use super::{
    Clip, ClipContent, ClipOpError, ClipSights, ClipSpec, EditOutcome, GapPolicy, HandCare,
    KnobTake, LinkPolicy, Project, Speed,
};
use crate::model::{
    clip_style::ClipStyle,
    ids::{ClipId, MediaId},
    keyframe::{KeyframeError, KeyframeParameter, StyleParameter, TrackRef},
    media::MediaKind,
    motion::{Edge, PosedLook},
    physics::{Bodies, BodyBoard, ForceKind, Physics, PhysicsRole, Pieces, Ride, Start},
    simulation::{ParticleOrigin, Simulation},
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use effect_catalog::KnobValues;
use property::KnobValue;
use std::sync::Arc;

/// Шагов расчёта в секунду. Не настройка: от шага зависит, кто куда упадёт, и с другим числом разъехались бы все
/// готовые проекты.
pub const PHYSICS_STEPS: i64 = 60;
const STEP: i64 = TICKS_PER_SECOND / PHYSICS_STEPS;

impl ClipSights {
    /// Расчёт физики монтажа, в котором клип стоит. `None` — там никто не падает.
    pub fn bodies(&self) -> Option<Arc<dyn Bodies>> {
        self.bodies.as_ref().and_then(BodyBoard::bodies)
    }
}

impl ClipSpec {
    /// Сила: ветер, тяжесть, вихрь.
    pub fn force(kind: ForceKind, timeline: TimeRange) -> Self {
        Self {
            name: kind.label().to_owned(),
            content: ClipContent::Force,
            text_presentation: None,
            stream: MediaKind::Video,
            timeline,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: Some(Box::new(Physics::new(PhysicsRole::Force(kind)))),
        }
    }

    /// Клип под своим именем.
    pub fn named(mut self, name: &str) -> Self {
        name.clone_into(&mut self.name);
        self
    }

    /// Клип сразу участвует в физике.
    pub fn with_physics(mut self, physics: Physics) -> Self {
        self.physics = Some(Box::new(physics));
        self
    }
}

impl Clip {
    /// Физика клипа. `None` — он в ней не участвует.
    pub const fn physics(&self) -> Option<&Physics> {
        self.physics.as_ref()
    }

    pub(super) const fn physics_mut(&mut self) -> Option<&mut Physics> {
        self.physics.as_mut()
    }

    pub(super) fn keyed_physics(&mut self) -> Result<&mut Physics, KeyframeError> {
        self.physics_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Сила, которая действует только в своём круге: у такой есть место.
    pub fn has_reach(&self) -> bool {
        let force = self.physics().and_then(Physics::force);
        self.is_force() && force.is_some_and(|force| !force.is_everywhere())
    }

    /// Нужен ли клипу ответ расчёта: он падает сам или пускает искры от чужих ударов.
    pub(super) fn asks_physics(&self) -> bool {
        let is_from_hits = |own: &Simulation| own.origin_at(Time::ZERO) == ParticleOrigin::Hits;
        self.released_at().is_some() || self.simulation().is_some_and(is_from_hits)
    }

    pub const fn is_force(&self) -> bool {
        matches!(self.content, ClipContent::Force)
    }

    /// Есть ли у клипа край, которым можно удариться. Облако частиц и размноженная картинка — не одно тело.
    pub fn can_have_body(&self) -> bool {
        self.has_picture() && self.simulation().is_none() && self.copies().is_none()
    }

    /// На что распадается тело клипа. Части есть только у титра.
    pub fn body_pieces(&self) -> Option<Pieces> {
        let physics = self.physics().filter(|_| self.can_have_body())?;
        if physics.force().is_some() {
            return None;
        }
        Some(match self.content {
            ClipContent::Text { .. } => physics.pieces(),
            _ => Pieces::Whole,
        })
    }

    /// Падает ли клип по частям: тогда его картинка стоит на месте, а движутся буквы внутри неё.
    pub fn falls_apart(&self) -> bool {
        self.physics().is_some_and(Physics::is_solid)
            && self
                .body_pieces()
                .is_some_and(|pieces| pieces != Pieces::Whole)
    }

    /// Момент монтажа, с которого клип ведёт физика, на границе шага расчёта. `None` — он не падает.
    pub fn released_at(&self) -> Option<Time> {
        let physics = self.physics().filter(|physics| physics.is_solid())?;
        if physics.on_keys().is_some() {
            return None;
        }
        self.body_pieces()?;
        let local = match physics.start() {
            Start::At(local) => local,
            // Ждать удара тело начинает, когда встало на своё место.
            Start::AfterIn | Start::WhenHit => self.edge_motion(Edge::In),
        };
        let moment = self.start().ticks().saturating_add(local.ticks());
        let steps = moment.div_euclid(STEP) + i64::from(moment.rem_euclid(STEP) > 0);
        Some(Time::from_ticks(steps.saturating_mul(STEP)))
    }

    /// Момент, в который ручки ещё ведут клип: дальше отпускания они ничего не двигают.
    pub(super) fn led_until(&self, at: Time) -> Time {
        self.released_at().map_or(at, |released| at.min(released))
    }

    /// Куда физика увела клип целиком. `None` — его ещё не отпустили, он распался на буквы или расчёта нет.
    pub fn ride_of_fall(&self, at: Time, sights: &ClipSights) -> Option<Ride> {
        self.released_at().filter(|released| at > *released)?;
        if self.falls_apart() {
            return None;
        }
        let bodies = sights.bodies()?;
        bodies.ride_at(self.id(), at)
    }

    /// Клип там, куда его увела физика.
    pub(super) fn fallen(&self, own: PosedLook, at: Time, sights: &ClipSights) -> PosedLook {
        let Some(ride) = self.ride_of_fall(at, sights) else {
            return own;
        };
        let mut fallen = own;
        fallen.middle = ride.carried(fallen.middle);
        let pivot = ride.carried(fallen.style.pivot_place());
        let moved = pivot.minus(fallen.style.pivot_place());
        fallen.style.pos_x += moved.x;
        fallen.style.pos_y += moved.y;
        fallen.style.rotation += ride.turn;
        fallen
    }
}

impl Clip {
    /// Ручки, которыми падение ложится на ключи.
    fn place_knobs(&self) -> Vec<KeyframeParameter> {
        let mut knobs = if self.style().separate_axes {
            vec![
                StyleParameter::PositionX.into(),
                StyleParameter::PositionY.into(),
            ]
        } else {
            vec![KeyframeParameter::Position]
        };
        knobs.push(StyleParameter::Rotation.into());
        knobs
    }

    /// Падает ли клип целиком и досчитан ли он до конца: тогда падение можно переложить на ключи.
    pub fn is_fall_known(&self, sights: &ClipSights) -> bool {
        let known = sights.bodies().and_then(|bodies| bodies.readiness());
        let is_counted = known.is_some_and(|known| known.ready >= known.end.min(self.end()));
        is_counted && self.released_at().is_some() && !self.falls_apart()
    }

    /// Падение по кадрам: с какого момента клипа и какими были ручки. `None` — он не падает целиком или расчёт ещё не
    /// дошёл до его конца.
    pub fn fall_takes(&self, sights: &ClipSights, frame: Time) -> Option<(Time, Vec<KnobTake>)> {
        let released = self.released_at().filter(|_| self.is_fall_known(sights))?;
        let last = self.end().ticks() - 1;
        let step = frame.ticks().max(1);
        let moments = (0..).map(|number| released.ticks() + number * step);
        let mut moments: Vec<i64> = moments.take_while(|at| *at < last).collect();
        moments.push(last);
        let looks: Vec<_> = moments
            .iter()
            .map(|at| self.posed_look_at(Time::from_ticks(*at), sights).style)
            .collect();
        let take = |parameter: KeyframeParameter| {
            let value_of = |style: &ClipStyle| match parameter {
                KeyframeParameter::Style(knob) => KnobValue::Number(knob.read(style)),
                _ => KnobValue::Vector2([style.pos_x, style.pos_y]),
            };
            let samples = moments.iter().zip(&looks);
            let samples = samples.map(|(at, style)| {
                let local = Time::from_ticks(at - self.start().ticks());
                (local, value_of(style))
            });
            KnobTake {
                parameter,
                samples: samples.collect(),
            }
        };
        let takes = self.place_knobs().into_iter().map(take).collect();
        Some((self.local_time(released), takes))
    }

    /// Куда физика увела каждую часть титра. `None` — его ещё не отпустили или расчёта нет.
    pub fn fallen_pieces_at(&self, at: Time, sights: &ClipSights) -> Option<Vec<Option<Ride>>> {
        let released = self.released_at().filter(|_| self.falls_apart())?;
        if at <= released {
            return None;
        }
        let bodies = sights.bodies()?;
        bodies.pieces_at(self.id(), at)
    }
}

impl Project {
    /// Доска, на которой расчёт показывает, где сейчас тела открытого монтажа.
    pub const fn body_board(&self) -> &BodyBoard {
        &self.bodies
    }

    /// Тот же документ, который смотрит на другую доску.
    #[must_use]
    pub fn with_bodies(&self, bodies: BodyBoard) -> Self {
        Self {
            bodies,
            ..self.clone()
        }
    }

    /// Включает физику с такими ручками или выключает её вместе с ключами.
    pub fn set_clip_physics(
        &mut self,
        clip: ClipId,
        physics: Option<Physics>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let asks_for_force = |physics: &Physics| physics.force().is_some();
        let is_fitting = match &physics {
            // Сила без физики — пустой клип: убирают её вместе с ним.
            None => !clip.is_force(),
            Some(physics) => {
                asks_for_force(physics) == clip.is_force()
                    && (clip.is_force() || clip.can_have_body())
            }
        };
        if !is_fitting {
            return Err(ClipOpError::PhysicsRejected);
        }
        let is_new = clip.physics != physics;
        clip.physics = physics;
        Ok(EditOutcome::of(is_new))
    }

    /// Новые постоянные значения ручек физики.
    pub fn set_physics_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let is_force = clip.is_force();
            let physics = clip.keyed_physics()?;
            let mut changed = physics.clone();
            for (key, value) in values {
                changed.set_constant(*key, value);
            }
            // Титр ветром не становится, и наоборот.
            if changed.force().is_some() != is_force {
                return Err(KeyframeError::ParameterNotAnimated);
            }
            *physics = changed;
            Ok(())
        })
    }

    /// Меняет вид силы. Имя, которое клип получил от прежнего вида, меняется тоже.
    pub fn set_force_kind(
        &mut self,
        clip: ClipId,
        force: ForceKind,
    ) -> Result<EditOutcome, ClipOpError> {
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let before = physics.force().ok_or(ClipOpError::PhysicsRejected)?;
        if before == force {
            return Ok(EditOutcome::Unchanged);
        }
        physics.become_force(force);
        if own.name == before.label() {
            force.label().clone_into(&mut own.name);
        }
        Ok(EditOutcome::Changed)
    }

    /// Называет клип `other` в «Collides with» или вычёркивает его. Разрезанный предмет — один предмет.
    pub fn toggle_physics_name(
        &mut self,
        clip: ClipId,
        other: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        if clip == other || self.clip(other).is_none() {
            return Err(ClipOpError::ClipNotFound);
        }
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let named = physics.named_mut();
        if named.contains(&other) {
            named.retain(|known| *known != other);
        } else {
            named.push(other);
        }
        Ok(EditOutcome::Changed)
    }

    /// Падение ложится ключами места и поворота. `takes` — где клип был на каждом кадре с момента `from` от своего
    /// начала.
    pub fn turn_fall_into_keys(
        &mut self,
        clip: ClipId,
        from: Time,
        takes: &[KnobTake],
    ) -> Result<EditOutcome, ClipOpError> {
        let own = self.editable_clip_mut(clip)?;
        if own.falls_apart() || own.released_at().is_none() {
            return Err(ClipOpError::PhysicsRejected);
        }
        // Физика не дрожит, сглаживать нечего, а ошибка в полточки кадра глазу не видна.
        let care = HandCare {
            smoothing: Time::ZERO,
            looseness: 0.0005,
        };
        self.record_clip_knobs(clip, takes, care)?;
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        physics.set_on_keys(Some(from));
        Ok(EditOutcome::Changed)
    }

    /// Ключи падения уходят, и клип снова падает сам.
    pub fn bring_fall_back(&mut self, clip: ClipId) -> Result<EditOutcome, ClipOpError> {
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let Some(from) = physics.on_keys() else {
            return Ok(EditOutcome::Unchanged);
        };
        physics.set_on_keys(None);
        for parameter in own.place_knobs() {
            let own = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
            let track = own.keyframe_track(parameter);
            let keys = track.map_or_else(Vec::new, TrackRef::keys);
            let mut times: Vec<Time> = keys.into_iter().map(|key| key.at).collect();
            // Ключ, с которого началось падение, нужен, только если до него клип вели свои ключи.
            let has_own = times.iter().any(|at| *at < from);
            times.retain(|at| if has_own { *at > from } else { *at >= from });
            // С последним убранным ключом ручка остаётся на его значении: пусть это будет самый ранний.
            for at in times.into_iter().rev() {
                self.delete_clip_keyframe(clip, parameter, at)?;
            }
        }
        Ok(EditOutcome::Changed)
    }

    /// Что звучит при ударе. Файл без звука не годится.
    pub fn set_hit_sound(
        &mut self,
        clip: ClipId,
        sound: Option<MediaId>,
    ) -> Result<EditOutcome, ClipOpError> {
        let is_heard = |media: MediaId| {
            let source = self.media_source(media);
            source.is_some_and(|source| source.streams().has(MediaKind::Audio))
        };
        if sound.is_some_and(|media| !is_heard(media)) {
            return Err(ClipOpError::MediaSourceNotFound);
        }
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        if physics.sound() == sound {
            return Ok(EditOutcome::Unchanged);
        }
        physics.set_sound(sound);
        Ok(EditOutcome::Changed)
    }

    /// Меняет частицы, которые вылетают от ударов клипа. Новые ложатся своим клипом над ним.
    pub fn release_at_hits(
        &mut self,
        clip: ClipId,
        particles: Option<ClipSpec>,
    ) -> Result<EditOutcome, ClipOpError> {
        let known: Vec<ClipId> = self
            .hit_particles_of(clip)
            .iter()
            .map(|own| own.id())
            .collect();
        if known.is_empty() && particles.is_none() {
            return Ok(EditOutcome::Unchanged);
        }
        // Старые исчезнут, только если новым нашлось место.
        let mut changed = self.clone();
        if !known.is_empty() {
            changed.delete_clips(&known, GapPolicy::Keep, LinkPolicy::PreserveLinks)?;
        }
        if let Some(spec) = particles {
            changed.connect_clip(spec)?;
        }
        *self = changed;
        Ok(EditOutcome::Changed)
    }

    /// Частицы, которые вылетают от ударов этого клипа.
    pub fn hit_particles_of(&self, clip: ClipId) -> Vec<&Clip> {
        let clips = self.tracks.iter().flat_map(|track| track.clips());
        let from_hits = clips.filter(|other| {
            other.simulation().is_some_and(|own| {
                own.origin_at(Time::ZERO) == ParticleOrigin::Hits && own.source().contains(&clip)
            })
        });
        from_hits.collect()
    }

    /// Кто ещё участвует в физике рядом с этим клипом: видны они хоть в один момент вместе. Ближние по дорожкам —
    /// первыми.
    pub fn bodies_beside(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| {
            other.enabled() && other.body_pieces().is_some()
        })
    }

    /// Участвует ли в открытом монтаже в физике хоть кто-нибудь, кто падает.
    pub fn has_falling_clips(&self) -> bool {
        let mut clips = self.tracks.iter().flat_map(|track| track.clips());
        clips.any(|clip| clip.enabled() && clip.released_at().is_some())
    }
}

#[cfg(test)]
#[path = "physics_tests.rs"]
mod tests;
