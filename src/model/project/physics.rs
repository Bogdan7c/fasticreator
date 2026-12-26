//! Физика клипов: включить, выключить, поставить ручки, назвать тех, с кем тело сталкивается, и показать клип там,
//! куда его увёл расчёт.
use super::{Clip, ClipContent, ClipOpError, ClipSights, ClipSpec, EditOutcome, Project, Speed};
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeError,
    media::MediaKind,
    motion::{Edge, PosedLook},
    physics::{BodyBoard, ForceKind, Physics, PhysicsRole, Pieces, Ride, Start},
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use effect_catalog::KnobValues;

/// Шагов расчёта в секунду. Не настройка: от шага зависит, кто куда упадёт, и с другим числом разъехались бы все
/// готовые проекты.
pub const PHYSICS_STEPS: i64 = 60;
const STEP: i64 = TICKS_PER_SECOND / PHYSICS_STEPS;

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
            physics: Some(Physics::new(PhysicsRole::Force(kind))),
        }
    }

    /// Клип под своим именем.
    pub fn named(mut self, name: &str) -> Self {
        name.clone_into(&mut self.name);
        self
    }

    /// Клип сразу участвует в физике.
    pub fn with_physics(mut self, physics: Physics) -> Self {
        self.physics = Some(physics);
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
        let bodies = sights.bodies.as_ref().and_then(BodyBoard::bodies)?;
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
    /// Куда физика увела каждую часть титра. `None` — его ещё не отпустили или расчёта нет.
    pub fn fallen_pieces_at(&self, at: Time, sights: &ClipSights) -> Option<Vec<Option<Ride>>> {
        let released = self.released_at()?;
        if at <= released {
            return None;
        }
        let bodies = sights.bodies.as_ref().and_then(BodyBoard::bodies)?;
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
