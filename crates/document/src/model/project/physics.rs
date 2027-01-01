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
    knowledge::Knowledge,
    knowledge::Told,
    mask::MaskVector,
    media::MediaKind,
    motion::{Edge, PosedLook},
    physics::{
        Bodies, ForceKind, JointKind, LimpCourse, LinkKind, MatterKind, MeetingRule, Physics,
        PhysicsKnob, PhysicsRole, Pieces, Ride, Rings, RoleGround, Start, coiled,
    },
    settings::FrameSize,
    shape::ShapeBuild,
    simulation::{ParticleOrigin, Simulation, frame_ratio},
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
    /// Расчёт физики монтажа, в котором клип стоит: его читает рисование. `None` — там никто не падает.
    pub fn bodies(&self) -> Option<Arc<dyn Bodies>> {
        self.bodies.as_ref()?.stage().cloned()
    }

    /// Расчёт, без которого клип не поставить на место: падает он сам, предмет, за который он держится, или тот, за кем он едет. У клипов
    /// одного монтажа расчёт один, и которым путём до него дошли, неважно. `None` — физика этому клипу не нужна.
    pub fn leans_on(&self) -> Option<Arc<dyn Bodies>> {
        let around = || {
            self.stages_around()
                .find_map(|stage| stage.sights.leans_on())
        };
        self.bodies().or_else(around)
    }

    /// Что расчёт говорит о клипе `clip` в момент `at`. `None` — клип не падает или ответа ещё нет.
    pub(in crate::model) fn ask_bodies<T>(
        &self,
        clip: ClipId,
        at: Time,
        question: impl FnOnce(&dyn Bodies) -> Told<T>,
    ) -> Option<T> {
        self.bodies.as_ref()?.ask((clip, at), question)
    }
}

impl ClipSpec {
    /// Сила: ветер, тяжесть, вихрь.
    pub fn force(kind: ForceKind, timeline: TimeRange) -> Self {
        Self::unseen(kind.label(), PhysicsRole::Force(kind), timeline)
    }

    /// Шарнир или мотор. Стоит там, куда его поставили, и скрепляет названные предметы.
    pub fn joint(kind: JointKind, timeline: TimeRange) -> Self {
        Self::unseen(kind.label(), PhysicsRole::Joint(kind), timeline)
    }

    /// Вода, песок, снег. Льётся оттуда, где стоит клип, а размеры подогнаны под кадр.
    pub fn matter(kind: MatterKind, frame: FrameSize, timeline: TimeRange) -> Self {
        let mut physics = Physics::default();
        physics.become_matter(kind, frame_ratio(frame));
        Self {
            content: ClipContent::Matter,
            physics: Some(Box::new(physics)),
            ..Self::unseen(kind.label(), PhysicsRole::Matter(kind), timeline)
        }
    }

    /// Клип, который участвует в физике, а картинки не имеет.
    fn unseen(name: &str, role: PhysicsRole, timeline: TimeRange) -> Self {
        Self {
            name: name.to_owned(),
            content: ClipContent::Force,
            text_presentation: None,
            stream: MediaKind::Video,
            timeline,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: Some(Box::new(Physics::new(role))),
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
    pub fn physics(&self) -> Option<&Physics> {
        self.physics.as_ref()
    }

    pub(super) fn physics_mut(&mut self) -> Option<&mut Physics> {
        self.physics.as_mut()
    }

    pub(super) fn keyed_physics(&mut self) -> Result<&mut Physics, KeyframeError> {
        self.physics_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Сила, которая действует только в своём круге, или шарнир: у таких есть место.
    pub fn has_reach(&self) -> bool {
        let role = self.physics().map(Physics::role);
        self.is_force()
            && match role {
                Some(PhysicsRole::Force(force)) => !force.is_everywhere(),
                Some(PhysicsRole::Joint(_)) => true,
                _ => false,
            }
    }

    /// Верёвка, пружина. `None` — линия обычная.
    pub fn tether(&self) -> Option<LinkKind> {
        match self.physics()?.role() {
            PhysicsRole::Link(link) if self.is_open_line() => Some(link),
            _ => None,
        }
    }

    /// Шарнир, мотор.
    pub fn joint(&self) -> Option<JointKind> {
        match self.physics()?.role() {
            PhysicsRole::Joint(joint) if self.is_force() => Some(joint),
            _ => None,
        }
    }

    /// Линия с двумя концами: из неё выходит верёвка.
    pub fn is_open_line(&self) -> bool {
        self.shape()
            .is_some_and(|shape| match shape.kind().build() {
                ShapeBuild::Line => true,
                ShapeBuild::Path => !shape.is_closed_path(),
                ShapeBuild::Box => false,
            })
    }

    /// Может ли клип так участвовать в физике.
    pub fn suits(&self, role: PhysicsRole) -> bool {
        match role.ground() {
            RoleGround::Picture => !self.is_force() && self.can_have_body(),
            RoleGround::Contents => self.compound().is_some() && self.can_have_body(),
            RoleGround::Line => self.is_open_line() && self.copies().is_none(),
            RoleGround::Nothing => self.is_force(),
            RoleGround::Matter => self.is_matter(),
        }
    }

    /// Нужен ли клипу ответ расчёта: он падает сам или пускает искры от чужих ударов.
    pub(super) fn asks_physics(&self) -> bool {
        let is_from_hits = |own: &Simulation| own.origin_at(Time::ZERO) == ParticleOrigin::Hits;
        self.runs_physics()
            || self.tether().is_some()
            || self.simulation().is_some_and(is_from_hits)
    }

    /// Заставляет ли клип считать мир: он падает, льётся или рябит.
    pub fn runs_physics(&self) -> bool {
        self.released_at().is_some() || self.is_matter() || self.has_ripples()
    }

    /// Есть ли на клипе включённая рябь.
    pub fn has_ripples(&self) -> bool {
        let mut effects = self.effects().instances().iter();
        effects.any(|effect| effect.enabled() && effect.ripples().is_some())
    }

    /// Вода, песок, снег.
    pub fn is_matter(&self) -> bool {
        matches!(self.content, ClipContent::Matter)
    }

    pub fn is_force(&self) -> bool {
        matches!(self.content, ClipContent::Force)
    }

    /// Есть ли у клипа край, которым можно удариться. Облако частиц и размноженная картинка — не одно тело.
    pub fn can_have_body(&self) -> bool {
        self.has_picture()
            && self.simulation().is_none()
            && !self.is_matter()
            && self.copies().is_none()
    }

    /// На что распадается тело клипа. Части есть только у титра.
    pub fn body_pieces(&self) -> Option<Pieces> {
        let physics = self.physics().filter(|_| self.can_have_body())?;
        if physics.role().ground() != RoleGround::Picture {
            return None;
        }
        Some(match self.content {
            // Полотнище у титра одно, и бьётся он тоже весь: осколки режут из одной картинки.
            ClipContent::Text { .. }
                if !matches!(physics.role(), PhysicsRole::Cloth | PhysicsRole::Brittle) =>
            {
                physics.pieces()
            }
            _ => Pieces::Whole,
        })
    }

    /// Падает ли клип по частям, твёрдым или мягким: тогда его картинка стоит на месте, а движутся буквы внутри неё.
    pub fn falls_apart(&self) -> bool {
        let role = self.physics().map(Physics::role);
        matches!(role, Some(PhysicsRole::Solid | PhysicsRole::Soft))
            && self
                .body_pieces()
                .is_some_and(|pieces| pieces != Pieces::Whole)
    }

    /// Момент монтажа, с которого клип ведёт физика, на границе шага расчёта. `None` — он не падает.
    pub fn released_at(&self) -> Option<Time> {
        let physics = self.physics()?;
        if physics.on_keys().is_some() {
            return None;
        }
        let is_rope = self.tether() == Some(LinkKind::Rope);
        if !is_rope && !(physics.role().falls() && self.body_pieces().is_some()) {
            return None;
        }
        let local = match physics.start() {
            // Верёвка висит с самого начала: появления она не ждёт.
            _ if is_rope => Time::ZERO,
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
        // Ткань приколота к своей рамке, а верёвка — к своим концам: их анимация идёт дальше.
        let is_let_go = self.physics().is_some_and(|own| match own.role() {
            PhysicsRole::Solid | PhysicsRole::Soft => true,
            PhysicsRole::Brittle => !own.flag(PhysicsKnob::Stays),
            _ => false,
        });
        let released = self.released_at().filter(|_| is_let_go);
        released.map_or(at, |released| at.min(released))
    }

    /// Куда физика увела клип целиком. `None` — его ещё не отпустили, он распался на буквы или расчёта нет.
    pub fn ride_of_fall(&self, at: Time, sights: &ClipSights) -> Option<Ride> {
        self.released_at().filter(|released| at > *released)?;
        if self.falls_apart() || self.is_limp() {
            return None;
        }
        sights.ask_bodies(self.id(), at, |bodies| bodies.ride_at(self.id(), at))
    }

    /// Гнётся ли сама картинка клипа: тогда её рисуют по узелкам.
    pub fn is_limp(&self) -> bool {
        self.body_pieces().is_some() && self.physics().is_some_and(|own| own.role().is_limp())
    }

    /// Бьётся ли клип: тогда его картинку рисуют по осколкам.
    pub fn is_brittle(&self) -> bool {
        self.body_pieces().is_some()
            && self
                .physics()
                .is_some_and(|own| own.role() == PhysicsRole::Brittle)
    }

    /// Ставит ли физика его картинку по частям: по узелкам или по осколкам.
    pub fn is_drawn_in_parts(&self) -> bool {
        self.is_limp() || self.is_brittle()
    }

    /// Отпустили ли клип к этому моменту.
    pub fn is_let_go_at(&self, at: Time) -> bool {
        self.released_at().is_some_and(|released| at > released)
    }

    /// Края того, что гнётся или распалось на буквы, на экране. `None` — клип цел и твёрд, его ещё не отпустили или
    /// ответа ещё нет.
    pub fn fallen_rings_at(&self, at: Time, sights: &ClipSights) -> Option<Rings> {
        let has_parts =
            self.falls_apart() || self.is_limp() || self.is_brittle() || self.tether().is_some();
        if !has_parts || !self.is_let_go_at(at) {
            return None;
        }
        sights.ask_bodies(self.id(), at, |bodies| bodies.rings_at(self.id(), at))
    }

    /// Чьё тело везёт клип в этот момент: его собственное или того, кому он принадлежит. `None` — никто не везёт:
    /// клип стоит или распался на части.
    pub fn carried_by(&self, at: Time, sights: &ClipSights) -> Option<(ClipId, Arc<dyn Bodies>)> {
        if self.is_let_go_at(at) {
            let is_whole = !self.falls_apart() && !self.is_limp() && self.tether().is_none();
            let bodies = sights.bodies().filter(|_| is_whole)?;
            return Some((self.id(), bodies));
        }
        let parent = self.parent_at(at, sights)?;
        parent.clip.carried_by(at, &parent.sights)
    }

    /// Ход верёвки или пружины в точках клипа, у которого концы линии стоят в `ends`. `None` — линия такая, какой её
    /// провели.
    pub(super) fn limp_course(
        &self,
        at: Time,
        style: &ClipStyle,
        ends: [MaskVector; 2],
        sights: &ClipSights,
    ) -> Option<LimpCourse> {
        match self.tether()? {
            LinkKind::Rope => {
                let runs = self.fallen_rings_at(at, sights)?;
                let runs = runs.iter().filter(|run| run.len() > 1);
                let own = runs.map(|run| run.iter().map(|place| style.untouched(*place)).collect());
                Some(own.collect())
            }
            LinkKind::Spring => {
                let physics = self.physics()?;
                let number = |knob| physics.number_at(knob, self.local_time(at));
                let coils = number(PhysicsKnob::Coils).max(0.0) as u32;
                Some(coiled(ends, coils, number(PhysicsKnob::CoilWidth)))
            }
        }
    }

    /// Клип там, куда его увела физика.
    pub(super) fn fallen(&self, own: PosedLook, at: Time, sights: &ClipSights) -> PosedLook {
        match self.ride_of_fall(at, sights) {
            Some(ride) => Self::carried_look(own, &ride),
            None => own,
        }
    }

    /// Вид клипа, который уехал вместе с телом.
    fn carried_look(own: PosedLook, ride: &Ride) -> PosedLook {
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

    /// Можно ли вообще сказать его падение ключами места и поворота. Гнущемуся их не хватило бы.
    pub fn can_turn_into_keys(&self) -> bool {
        self.physics().is_some_and(Physics::is_solid)
    }

    /// Падает ли клип целиком и досчитан ли он до конца: тогда падение можно переложить на ключи.
    pub fn is_fall_known(&self, sights: &ClipSights) -> bool {
        let known = sights.bodies().and_then(|bodies| bodies.readiness());
        let is_counted = known.is_some_and(|known| known.ready >= known.end.min(self.end()));
        let is_whole = self.can_turn_into_keys() && !self.falls_apart();
        is_counted && is_whole && self.released_at().is_some()
    }

    /// Падение по кадрам: с какого момента клипа и какими были ручки. `None` — он не падает целиком или расчёт ещё не
    /// дошёл до его конца.
    ///
    /// Состояние тел живёт только в видеопамяти, а это — разрешённый ответ процессору: ключи хранит документ, и другого места у них нет. Спрашивают о них по щелчку человека, об одном теле и только
    /// о его местах; всю ленту не читают, и от числа тел размер ответа не зависит.
    pub fn fall_takes(&self, sights: &ClipSights, frame: Time) -> Option<(Time, Vec<KnobTake>)> {
        let released = self.released_at().filter(|_| self.is_fall_known(sights))?;
        let last = self.end().ticks() - 1;
        let step = frame.ticks().max(1);
        let moments = (0..).map(|number| released.ticks() + number * step);
        let mut moments: Vec<i64> = moments.take_while(|at| *at < last).collect();
        moments.push(last);
        let times: Vec<Time> = moments.iter().copied().map(Time::from_ticks).collect();
        let rides = sights.ask_bodies(self.id(), released, |bodies| {
            bodies.rides_of(self.id(), &times)
        })?;
        let led = times.iter().zip(&rides);
        let looks: Vec<ClipStyle> = led
            .map(|(at, ride)| Self::carried_look(self.led_look_at(*at, sights), ride).style)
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

    /// Где в эти моменты были середины частей клипа: по списку мест на часть.
    pub fn fallen_way(&self, moments: &[Time], sights: &ClipSights) -> Vec<Vec<MaskVector>> {
        let first = moments.first().filter(|_| self.released_at().is_some());
        let way = first.and_then(|first| {
            sights.ask_bodies(self.id(), *first, |bodies| {
                bodies.way_of(self.id(), moments)
            })
        });
        way.unwrap_or_default()
    }
}

impl Project {
    /// Включает физику с такими ручками или выключает её вместе с ключами.
    pub(crate) fn set_clip_physics(
        &mut self,
        clip: ClipId,
        physics: Option<Physics>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let is_fitting = match &physics {
            // Сила и вещество без физики — пустой клип: убирают её вместе с ним.
            None => !clip.is_force() && !clip.is_matter(),
            Some(physics) => clip.suits(physics.role()),
        };
        if !is_fitting {
            return Err(ClipOpError::PhysicsRejected);
        }
        let is_new = clip.physics != physics;
        clip.physics = physics;
        Ok(EditOutcome::of(is_new))
    }

    /// Новые постоянные значения ручек физики.
    pub(crate) fn set_physics_values(
        &mut self,
        clip: ClipId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let mut changed = clip.keyed_physics()?.clone();
            for (key, value) in values {
                changed.set_constant(*key, value);
            }
            // Титр ветром не становится, а фотография — верёвкой.
            if !clip.suits(changed.role()) {
                return Err(KeyframeError::ParameterNotAnimated);
            }
            *clip.keyed_physics()? = changed;
            Ok(())
        })
    }

    /// Меняет вид силы. Имя, которое клип получил от прежнего вида, меняется тоже.
    pub(crate) fn set_force_kind(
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
    pub(crate) fn toggle_physics_name(
        &mut self,
        clip: ClipId,
        other: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let met = self.clip(other).filter(|_| clip != other);
        let met = met.ok_or(ClipOpError::ClipNotFound)?;
        // Графику зовут ради того, что в ней лежит: со своим отдельным миром она никого бы не встретила.
        let lets_in = met.physics().is_none() && self.could_join_in(met);
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let is_wanted = physics.meeting_rule() == MeetingRule::Only;
        let named = physics.named_mut();
        if named.contains(&other) {
            named.retain(|known| *known != other);
            return Ok(EditOutcome::Changed);
        }
        named.push(other);
        if is_wanted && lets_in {
            // На запертой дорожке графика остаётся какой была, а назвать её всё равно можно.
            let inside = Physics::new(PhysicsRole::Inside);
            match self.set_clip_physics(other, Some(inside)) {
                Ok(_) | Err(ClipOpError::TrackLocked) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(EditOutcome::Changed)
    }

    /// Падение ложится ключами места и поворота. `takes` — где клип был на каждом кадре с момента `from` от своего
    /// начала.
    pub(crate) fn turn_fall_into_keys(
        &mut self,
        clip: ClipId,
        from: Time,
        takes: &[KnobTake],
    ) -> Result<EditOutcome, ClipOpError> {
        let own = self.editable_clip_mut(clip)?;
        if !own.can_turn_into_keys() || own.falls_apart() || own.released_at().is_none() {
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
    pub(crate) fn bring_fall_back(&mut self, clip: ClipId) -> Result<EditOutcome, ClipOpError> {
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
    pub(crate) fn set_hit_sound(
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
    pub(crate) fn release_at_hits(
        &mut self,
        clip: ClipId,
        particles: Option<ClipSpec>,
        knowledge: &Knowledge,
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
            changed.delete_clips(
                &known,
                GapPolicy::Keep,
                LinkPolicy::PreserveLinks,
                knowledge,
            )?;
        }
        if let Some(spec) = particles {
            changed.connect_clip(spec)?;
        }
        *self = changed;
        Ok(EditOutcome::Changed)
    }

    /// Частицы, которые вылетают от ударов этого клипа.
    pub fn hit_particles_of(&self, clip: ClipId) -> Vec<&Clip> {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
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

    /// То же вместе с водой и песком: с ними сталкиваются, а держаться за них нельзя.
    pub fn met_beside(&self, clip: ClipId) -> Vec<&Clip> {
        self.neighbours_of(clip, |other| {
            other.enabled()
                && (other.body_pieces().is_some() || other.is_matter() || self.could_join_in(other))
        })
    }

    /// Есть ли у графики чем войти в общий мир, если её назовут.
    pub fn could_join_in(&self, clip: &Clip) -> bool {
        (clip.physics().is_none() || clip.joins_in())
            && clip.suits(PhysicsRole::Inside)
            && clip
                .compound()
                .is_some_and(|inside| self.has_physics_inside(inside))
    }

    /// Есть ли в открытом монтаже хоть кто-нибудь, ради кого считают мир.
    pub fn has_falling_clips(&self) -> bool {
        let mut clips = self.tracks().iter().flat_map(|track| track.clips());
        clips.any(|clip| clip.enabled() && clip.runs_physics())
    }
}

#[cfg(test)]
#[path = "physics_tests.rs"]
mod tests;
