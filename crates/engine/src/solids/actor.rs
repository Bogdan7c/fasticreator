//! Один участник мира: предмет, который на таймлайне может быть разрезан на куски, и его части.
use super::{
    Units,
    cast::Films,
    films::{Rings, STEPS_PER_FRAME, Shooting, Shots},
    lattice::Window,
};
use crate::{
    model::{
        ids::ClipId,
        mask::MaskVector,
        physics::{ComesFrom, Physics, PhysicsRole, Pieces, Start},
        project::{ClipContent, PHYSICS_STEPS},
        settings::FrameSize,
        time::{TICKS_PER_SECOND, Time},
    },
    plan::{Member, Part, track::PlaybackClip},
    timeline::to_media_time,
    titles::{glyph_rings, letters_on_frame, standing_poses},
};
use lettering::Typeset;
use media_engine::{
    render::{LetterPlace, letter_places},
    timeline::{PixelSize, TextCount},
};
use physics::Hold;
use std::{borrow::Cow, cell::OnceCell, ops::Range};

/// Тиков в одном шаге расчёта.
const STEP: i64 = TICKS_PER_SECOND / PHYSICS_STEPS;

/// Момент монтажа, в который начинается шаг.
pub(super) const fn moment_of(step: i64) -> Time {
    Time::from_ticks(step * STEP)
}

/// Шаг, в который попадает момент, и какая его доля прошла.
pub(super) fn step_at(moment: Time) -> (i64, f32) {
    let ticks = moment.ticks();
    let part = ticks.rem_euclid(STEP) as f32 / STEP as f32;
    (ticks.div_euclid(STEP), part)
}

pub(super) struct Actor {
    /// Куски одного предмета подряд: разрез падения не прерывает.
    pub(super) pieces: Vec<Member>,
    pub(super) role: PhysicsRole,
    pub(super) split: Pieces,
    /// Каким по счёту клип лежит сверху вниз.
    pub(super) layer: usize,
    /// Набор титра, который распадается на части.
    letters: Option<Letters>,
    /// Где он стоял, когда его отпустили.
    let_go: OnceCell<Vec<Stand>>,
}

struct Letters {
    set: Typeset,
    origin: [f64; 2],
    frame: PixelSize,
}

/// Где стоит предмет или его часть: перевод собственных точек в точки кадра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stand {
    rows: LetterPlace,
}

/// Мягкая часть предмета: край в точках нетронутого клипа и куда её успело увести движение букв.
pub(super) struct LimpShape {
    pub(super) rings: Rings,
    pub(super) shift: Shift,
}

/// Перевод точек клипа в точки клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shift(LetterPlace);

impl Shift {
    const STILL: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);

    /// Тот же перевод, что у `carried`: он прямые оставляет прямыми, и трёх точек хватает.
    fn of(carried: impl Fn([f32; 2]) -> Option<MaskVector>) -> Option<Self> {
        /// Точки далеко друг от друга: иначе разница мест потерялась бы в округлении.
        const APART: f32 = 256.0;
        let start = carried([0.0; 2])?;
        let side = |to: [f32; 2]| Some(carried(to)?.minus(start).times(1.0 / APART));
        let (across, down) = (side([APART, 0.0])?, side([0.0, APART])?);
        Some(Self([
            [across.x, down.x, start.x],
            [across.y, down.y, start.y],
        ]))
    }

    pub(super) fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        self.0.map(|row| row[0] * x + row[1] * y + row[2])
    }
}

impl Stand {
    /// Место клипа целиком.
    pub(super) fn of_clip(clip: &PlaybackClip, at: Time) -> Self {
        let look = clip.posed_look_at(at);
        let (sin, cos) = look.style.rotation.to_radians().sin_cos();
        let [wide, tall] = look.scale;
        Self {
            rows: [
                [cos * wide, -sin * tall, look.middle.x],
                [sin * wide, cos * tall, look.middle.y],
            ],
        }
    }

    /// Где в единицах расчёта точка `[x, y]` самого предмета, во сколько раз он больше своей формы и как повёрнут.
    pub(super) fn hold(&self, [x, y]: [f32; 2], units: Units) -> (Hold, f32) {
        let [across, down] = self.rows;
        let hold = Hold {
            place: units.point(self.on_frame([x, y])),
            // Направление вниз берём, а не вправо: ширину предмета форма уже учла, высоту — размер.
            turn: (-across[1]).atan2(down[1]),
        };
        (hold, across[1].hypot(down[1]))
    }

    /// Точка предмета в точках кадра.
    fn on_frame(&self, [x, y]: [f32; 2]) -> MaskVector {
        let [across, down] = self.rows;
        MaskVector::new(
            across[0] * x + across[1] * y + across[2],
            down[0] * x + down[1] * y + down[2],
        )
    }

    /// Во сколько раз предмет шире, чем выше.
    fn stretch(&self) -> f32 {
        let [across, down] = self.rows;
        let (wide, tall) = (across[0].hypot(down[0]), across[1].hypot(down[1]));
        if wide > 0.0 && tall > 0.0 {
            wide / tall
        } else {
            1.0
        }
    }
}

impl Actor {
    /// Собирает участников из клипов: куски разрезанного предмета становятся одним.
    pub(super) fn gather(members: &[Member], frame: FrameSize) -> Vec<Self> {
        let mut actors: Vec<Self> = Vec::new();
        for member in members {
            let before = actors.last_mut();
            let before = before.filter(|actor| {
                let last = actor.pieces.last();
                last.is_some_and(|last| {
                    last.part == member.part && last.clip.goes_on_in(&member.clip)
                })
            });
            match before {
                Some(actor) => actor.pieces.push(member.clone()),
                None => actors.extend(Self::new(member, frame)),
            }
        }
        for (layer, actor) in actors.iter_mut().enumerate() {
            actor.layer = layer;
        }
        actors
    }

    fn new(member: &Member, frame: FrameSize) -> Option<Self> {
        if member.part != Part::Takes {
            return Some(Self {
                role: PhysicsRole::Obstacle,
                split: Pieces::Whole,
                layer: 0,
                letters: None,
                let_go: OnceCell::new(),
                pieces: vec![member.clone()],
            });
        }
        let split = member.clip.body_pieces()?;
        let letters = (split != Pieces::Whole).then(|| Letters::of(&member.clip, frame));
        Some(Self {
            role: member.clip.physics()?.role(),
            split,
            layer: 0,
            letters: letters.flatten(),
            let_go: OnceCell::new(),
            pieces: vec![member.clone()],
        })
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = ClipId> + '_ {
        self.pieces.iter().map(|piece| piece.clip.id())
    }

    /// Кусок, который виден в этот момент.
    pub(super) fn shown_at(&self, at: Time) -> Option<&PlaybackClip> {
        let mut clips = self.pieces.iter().map(|piece| &piece.clip);
        clips.find(|clip| clip.timeline().contains(at))
    }

    pub(super) fn end(&self) -> Option<Time> {
        self.pieces.last().map(|piece| piece.clip.timeline().end())
    }

    /// Предмета в физике нет: он только даёт веществу свою форму.
    pub(super) fn is_silent(&self) -> bool {
        self.pieces[0].part != Part::Takes
    }

    /// Есть ли у предмета одно тело, которое бывает источником или сосудом, и то ли это, что нужно веществу.
    pub(super) fn gives_form(&self, from: ComesFrom) -> bool {
        let own = self.pieces[0].part;
        let wanted = self.pieces[0].clip.part_for(from);
        if (own == Part::GivesInside) != (wanted == Part::GivesInside) {
            return false;
        }
        self.split == Pieces::Whole
            && matches!(self.role, PhysicsRole::Obstacle | PhysicsRole::Solid)
    }

    /// Шаг, с которого предмет падает. `None` — он только мешает другим.
    pub(super) fn released(&self) -> Option<i64> {
        if self.is_silent() {
            return None;
        }
        let mut clips = self.pieces.iter().map(|piece| &piece.clip);
        // Разрезать могли и до отпускания: тогда отпускает его следующий кусок.
        let released = clips.find_map(|clip| {
            clip.released_at()
                .filter(|released| *released < clip.timeline().end())
        });
        released.map(|released| step_at(released).0)
    }

    pub(super) fn waits_for_touch(&self) -> bool {
        let physics = self.pieces.first().and_then(|piece| piece.clip.physics());
        physics.is_some_and(|physics| physics.start() == Start::WhenHit)
    }

    /// Момент, по которому снимают форму: предмет уже весь появился.
    fn posing_moment(&self) -> Time {
        let clip = &self.pieces[0].clip;
        self.released()
            .map_or_else(|| clip.settled_at(), moment_of)
            .clamp(clip.timeline().start(), clip.timeline().end())
    }

    /// Шаг, по которому снимают форму: к нему предмет весь на месте.
    pub(super) fn posing_step(&self) -> i64 {
        self.released()
            .unwrap_or_else(|| step_at(self.posing_moment()).0)
    }

    pub(super) fn physics(&self) -> Option<&Physics> {
        let own = self.pieces[0].clip.physics();
        own.filter(|_| !self.is_silent())
    }

    /// Во сколько раз предмет шире, чем выше: ширину форма учитывает сама, расчёт знает один размер.
    pub(super) fn stretch(&self) -> f32 {
        let stands = self.stands_of(&self.pieces[0].clip, self.posing_moment());
        stands.first().map_or(1.0, Stand::stretch)
    }

    /// Где на экране точка нетронутого клипа в начале шага.
    pub(super) fn on_frame(&self, spot: MaskVector, step: i64) -> MaskVector {
        let at = moment_of(step);
        let clip = self.shown_at(at).unwrap_or(&self.pieces[0].clip);
        clip.posed_look_at(at).on_frame(spot)
    }

    /// Рамка картинки от середины клипа: левый верхний и правый нижний углы.
    pub(super) fn picture_window(&self) -> Option<Window> {
        let area = self.pieces[0].area?;
        let half = area.size.times(0.5);
        let (low, high) = (area.center.minus(half), area.center.plus(half));
        Some([[low.x, low.y], [high.x, high.y]])
    }

    /// Каким отпустили гибкий предмет: во сколько раз он больше нетронутого и во сколько — шире, чем выше.
    pub(super) fn let_go_size(&self) -> (f32, f32) {
        let stand = Stand::of_clip(&self.pieces[0].clip, self.posing_moment());
        (
            stand.hold([0.0; 2], Units { pixels: 1.0 }).1,
            stand.stretch(),
        )
    }

    /// Где стоит гибкий предмет в начале шага и во сколько раз он сейчас больше, чем когда его отпустили.
    pub(super) fn limp_hold(&self, step: i64, units: Units) -> (Hold, f32) {
        let step = self.released().map_or(step, |released| step.min(released));
        self.frame_hold(step, units)
    }

    /// То же, но дальше отпускания: приколотое к рамке клипа едет за его анимацией.
    pub(super) fn frame_hold(&self, step: i64, units: Units) -> (Hold, f32) {
        let at = moment_of(step);
        let clip = self.shown_at(at).unwrap_or(&self.pieces[0].clip);
        let (hold, size) = Stand::of_clip(clip, at).hold([0.0; 2], units);
        let (usual, _) = self.let_go_size();
        (hold, if usual > 0.0 { size / usual } else { 1.0 })
    }

    /// Мягкие части в точках клипа. `None` — у части нет края.
    pub(super) fn limp_shapes(&self, films: &Films) -> Vec<Option<LimpShape>> {
        let own = self.own_outlines(films);
        let Some(letters) = &self.letters else {
            let still = Shift::STILL;
            let shapes = own.into_iter().map(|rings| {
                Some(LimpShape {
                    rings: rings?,
                    shift: still,
                })
            });
            return shapes.collect();
        };
        let corner = letters.corner();
        let clip = &self.pieces[0].clip;
        let at = self.posing_moment();
        let look = clip.posed_look_at(at);
        let stands = self.stands_of(clip, at);
        let shapes = own.into_iter().enumerate().map(|(part, rings)| {
            let stand = stands.get(part)?;
            let carried =
                |[x, y]: [f32; 2]| look.untouched(stand.on_frame([x - corner[0], y - corner[1]]));
            Some(LimpShape {
                rings: moved(rings?, corner),
                shift: Shift::of(carried).unwrap_or(Shift::STILL),
            })
        });
        shapes.collect()
    }

    /// Края всех частей в точках самого предмета, уже растянутые вширь. `None` — у части нет края: это пробел или
    /// пустая картинка.
    pub(super) fn outlines(&self, films: &Films) -> Vec<Option<Rings>> {
        let by = self.stretch();
        let own = self.own_outlines(films).into_iter();
        own.map(|rings| rings.map(|rings| wider(rings, by)))
            .collect()
    }

    /// Величина точки силуэта, по которому его обвели, в точках самого предмета. `None` — силуэта не снимали.
    pub(super) fn dot(&self, films: &Films) -> Option<f32> {
        let filmed = self.pieces.iter();
        let filmed = filmed.filter_map(|piece| films.get(&piece.clip.id()));
        let dot = filmed.map(|film| film.dot).reduce(f32::max)?;
        // Растягивают предмет только вширь.
        Some(dot * self.stretch().max(1.0))
    }

    fn own_outlines(&self, films: &Films) -> Vec<Option<Rings>> {
        let piece = &self.pieces[0];
        let at = self.posing_moment();
        if let Some(letters) = &self.letters {
            let units = letters.units(self.split);
            let rings = units.into_iter().map(|glyphs| {
                let rings: Vec<_> = glyphs
                    .iter()
                    .flat_map(|glyph| glyph_rings(&letters.set, *glyph))
                    .collect();
                (!rings.is_empty()).then_some(rings)
            });
            return rings.collect();
        }
        let filmed = films.get(&piece.clip.id());
        let rings = match piece.clip.content() {
            _ if filmed.is_some() => filmed.and_then(|film| film.frame(film.shots.first).cloned()),
            ClipContent::Shape(_) if piece.part == Part::GivesInside => {
                piece.clip.silhouette_at(at).map(holes_of)
            }
            ClipContent::Shape(_) => piece.clip.silhouette_at(at),
            ClipContent::Text { .. } => self.whole_title(&piece.clip),
            _ => piece.area.map(|area| {
                let corners = area.corners();
                vec![corners.iter().map(|corner| [corner.x, corner.y]).collect()]
            }),
        };
        vec![rings.filter(|rings| !rings.is_empty())]
    }

    /// Какие силуэты надо снять, чтобы собрать этот предмет. `span` — первый и последний шаг мира.
    pub(super) fn shootings(&self, (first, last): (i64, i64)) -> Vec<(ClipId, Shooting)> {
        let pieces = self.pieces.iter().enumerate();
        let shootings = pieces.filter_map(|(number, piece)| {
            let look = piece.look.clone()?;
            let is_alive = piece.bare.as_ref().is_some_and(|bare| bare.is_alive);
            if !is_alive {
                // Форма одна на все куски: та, с которой предмет отпустили.
                let shots = Shots { first: 0, count: 1 };
                let shooting = || Shooting::new(look, shots, vec![self.posing_moment()]);
                return (number == 0).then(|| (piece.clip.id(), shooting()));
            }
            let range = piece.clip.timeline();
            let from = step_at(range.start())
                .0
                .max(first)
                .div_euclid(STEPS_PER_FRAME);
            let to = step_at(range.end()).0.min(last).div_euclid(STEPS_PER_FRAME) + 1;
            let last_tick = Time::from_ticks(range.end().ticks() - 1);
            let moments: Vec<Time> = (from..=to)
                .map(|frame| moment_of(frame * STEPS_PER_FRAME).clamp(range.start(), last_tick))
                .collect();
            let shots = Shots {
                first: from,
                count: moments.len(),
            };
            Some((piece.clip.id(), Shooting::new(look, shots, moments)))
        });
        shootings.collect()
    }

    /// Силуэт по кадрам мира от `frames.start`, если форма предмета меняется. Точки — самого предмета.
    pub(super) fn living(&self, films: &Films, frames: Range<i64>) -> Option<Vec<Option<Rings>>> {
        let is_alive = |piece: &&Member| piece.bare.as_ref().is_some_and(|bare| bare.is_alive);
        let mut pieces = self.pieces.iter().filter(is_alive).peekable();
        pieces.peek()?;
        let stand = self.stands_of(&self.pieces[0].clip, self.posing_moment());
        let by = stand.first().map_or(1.0, Stand::stretch);
        let pieces: Vec<_> = pieces.collect();
        let rings_at = |frame: i64| {
            let at = moment_of(frame * STEPS_PER_FRAME);
            let shown = pieces.iter().find(|piece| {
                let range = piece.clip.timeline();
                range.contains(at)
            })?;
            let film = films.get(&shown.clip.id())?;
            film.frame(frame).map(|rings| wider(rings.clone(), by))
        };
        Some(frames.map(rings_at).collect())
    }

    /// Все буквы титра одним телом, от середины клипа.
    fn whole_title(&self, clip: &PlaybackClip) -> Option<Vec<Vec<[f32; 2]>>> {
        let letters = Letters::of(clip, clip.project_frame())?;
        let glyphs = 0..letters.set.glyphs.len();
        let rings = glyphs.flat_map(|glyph| glyph_rings(&letters.set, glyph));
        Some(moved(rings.collect(), letters.corner()))
    }

    /// Места всех частей в начале шага. После отпускания это место, где предмет отпустили: дальше он едет сам, а
    /// размер у него остаётся тот же.
    pub(super) fn stands_before(&self, step: i64) -> Cow<'_, [Stand]> {
        match self.released() {
            Some(released) if step >= released => {
                let stands = || self.stands_at(moment_of(released));
                Cow::Borrowed(self.let_go.get_or_init(stands))
            }
            _ => Cow::Owned(self.stands_at(moment_of(step))),
        }
    }

    fn stands_at(&self, at: Time) -> Vec<Stand> {
        let clip = self.shown_at(at).unwrap_or(&self.pieces[0].clip);
        self.stands_of(clip, at)
    }

    fn stands_of(&self, clip: &PlaybackClip, at: Time) -> Vec<Stand> {
        let Some(letters) = &self.letters else {
            return vec![Stand::of_clip(clip, at)];
        };
        let count = TextCount {
            letters: letters.set.letter_count,
            words: letters.set.word_count,
            lines: letters.set.lines.len(),
            scale: f64::from(letters.set.scale()),
        };
        let poses = standing_poses(clip, to_media_time(at), &count);
        let places = letter_places(&letters.set, letters.origin, &poses, letters.frame);
        let units = letters.units(self.split).into_iter();
        // Слово, которое появляется по буквам, стоит там, где первая из них.
        let stands = units.map(|glyphs| {
            let rows = glyphs.first().and_then(|glyph| places.get(*glyph));
            let still = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
            Stand {
                rows: rows.copied().unwrap_or(still),
            }
        });
        stands.collect()
    }
}

/// Края пустых мест внутри фигуры: линии, которые лежат внутри нечётного числа других.
fn holes_of(rings: Rings) -> Rings {
    let is_inside = |ring: &[[f32; 2]], [x, y]: [f32; 2]| {
        let ends = ring.iter().zip(ring.iter().cycle().skip(1));
        let crossed = ends.filter(|([ax, ay], [bx, by])| {
            (ay > &y) != (by > &y) && x < ax + (y - ay) / (by - ay) * (bx - ax)
        });
        crossed.count() % 2 == 1
    };
    let holes = rings.iter().enumerate().filter(|(own, ring)| {
        let others = rings.iter().enumerate().filter(|(other, _)| other != own);
        let start = ring.first().copied();
        let around = others.filter(|(_, other)| start.is_some_and(|start| is_inside(other, start)));
        around.count() % 2 == 1
    });
    holes.map(|(_, ring)| ring.clone()).collect()
}

/// Те же линии, но сдвинутые.
fn moved(rings: Rings, [across, down]: [f32; 2]) -> Rings {
    let rings = rings.into_iter();
    rings
        .map(|ring| {
            let ring = ring.into_iter();
            ring.map(|[x, y]| [x + across, y + down]).collect()
        })
        .collect()
}

/// Те же линии, но растянутые вширь.
fn wider(rings: Rings, by: f32) -> Rings {
    let rings = rings.into_iter();
    rings
        .map(|ring| ring.into_iter().map(|[x, y]| [x * by, y]).collect())
        .collect()
}

impl Letters {
    fn of(clip: &PlaybackClip, frame: FrameSize) -> Option<Self> {
        let ClipContent::Text { text } = clip.content() else {
            return None;
        };
        let presentation = clip.text_presentation()?;
        let style = presentation.style_at(clip.local_time(clip.settled_at()));
        let (set, origin) = letters_on_frame(text, presentation, &style, frame);
        Some(Self {
            set,
            origin,
            frame: PixelSize {
                width: frame.width(),
                height: frame.height(),
            },
        })
    }

    /// Где начало набора от середины клипа.
    fn corner(&self) -> [f32; 2] {
        let [left, top] = self.origin;
        [
            (left - f64::from(self.frame.width) / 2.0) as f32,
            (top - f64::from(self.frame.height) / 2.0) as f32,
        ]
    }

    /// Номера знаков каждой буквы или каждого слова по порядку чтения.
    fn units(&self, split: Pieces) -> Vec<Vec<usize>> {
        let count = match split {
            Pieces::Letters => self.set.letter_count,
            Pieces::Words => self.set.word_count,
            Pieces::Whole => return vec![(0..self.set.glyphs.len()).collect()],
        };
        let mut units = vec![Vec::new(); count];
        for (number, glyph) in self.set.glyphs.iter().enumerate() {
            let unit = match split {
                Pieces::Words => glyph.word,
                _ => glyph.letter,
            };
            if let Some(unit) = units.get_mut(unit) {
                unit.push(number);
            }
        }
        units
    }
}
