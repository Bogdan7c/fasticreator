//! Один участник мира: предмет, который на таймлайне может быть разрезан на куски, и его части.
use super::{
    Units,
    cast::Films,
    films::{Rings, STEPS_PER_FRAME, Shooting, Shots},
};
use crate::{
    engine::{
        plan::{Member, track::PlaybackClip},
        titles::{glyph_rings, letters_on_frame, standing_poses},
        to_media_time,
    },
    model::{
        ids::ClipId,
        physics::{PhysicsRole, Pieces, Start},
        project::{ClipContent, PHYSICS_STEPS},
        settings::FrameSize,
        time::{TICKS_PER_SECOND, Time},
    },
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

impl Stand {
    /// Где в единицах расчёта точка `[x, y]` самого предмета, во сколько раз он больше своей формы и как повёрнут.
    pub(super) fn hold(&self, [x, y]: [f32; 2], units: Units) -> (Hold, f32) {
        let [across, down] = self.rows;
        let place = [
            across[0] * x + across[1] * y + across[2],
            down[0] * x + down[1] * y + down[2],
        ];
        let hold = Hold {
            place: place.map(|side| units.length(side)),
            // Направление вниз берём, а не вправо: ширину предмета форма уже учла, высоту — размер.
            turn: (-across[1]).atan2(down[1]),
        };
        (hold, across[1].hypot(down[1]))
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
                last.is_some_and(|last| last.clip.goes_on_in(&member.clip))
            });
            match before {
                Some(actor) => actor.pieces.push(member.clone()),
                None => actors.extend(Self::new(member, frame)),
            }
        }
        actors
    }

    fn new(member: &Member, frame: FrameSize) -> Option<Self> {
        let split = member.clip.body_pieces()?;
        let letters = (split != Pieces::Whole).then(|| Letters::of(&member.clip, frame));
        Some(Self {
            role: member.clip.physics()?.role(),
            split,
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

    /// Шаг, с которого предмет падает. `None` — он только мешает другим.
    pub(super) fn released(&self) -> Option<i64> {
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

    /// Края всех частей в точках самого предмета. `None` — у части нет края: это пробел или пустая картинка.
    pub(super) fn outlines(&self, films: &Films) -> Vec<Option<Rings>> {
        let piece = &self.pieces[0];
        let at = self.posing_moment();
        let stretch = |stands: Vec<Stand>| stands.first().map_or(1.0, Stand::stretch);
        if let Some(letters) = &self.letters {
            let by = stretch(self.stands_of(&piece.clip, at));
            let units = letters.units(self.split);
            let rings = units.into_iter().map(|glyphs| {
                let rings: Vec<_> = glyphs
                    .iter()
                    .flat_map(|glyph| glyph_rings(&letters.set, *glyph))
                    .collect();
                (!rings.is_empty()).then(|| wider(rings, by))
            });
            return rings.collect();
        }
        let by = stretch(self.stands_of(&piece.clip, at));
        let filmed = films.get(&piece.clip.id());
        let rings = match piece.clip.content() {
            _ if filmed.is_some() => filmed.and_then(|film| film.frame(film.shots.first).cloned()),
            ClipContent::Shape(_) => piece.clip.silhouette_at(at),
            ClipContent::Text { .. } => self.whole_title(&piece.clip),
            _ => piece.area.map(|area| {
                let corners = area.corners();
                vec![corners.iter().map(|corner| [corner.x, corner.y]).collect()]
            }),
        };
        vec![
            rings
                .filter(|rings| !rings.is_empty())
                .map(|rings| wider(rings, by)),
        ]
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
        let [left, top] = letters.origin;
        let middle = [
            left - f64::from(letters.frame.width) / 2.0,
            top - f64::from(letters.frame.height) / 2.0,
        ];
        let glyphs = 0..letters.set.glyphs.len();
        let rings = glyphs.flat_map(|glyph| glyph_rings(&letters.set, glyph));
        let placed = rings.map(|ring| {
            let ring = ring.into_iter();
            ring.map(|[x, y]| [x + middle[0] as f32, y + middle[1] as f32])
                .collect()
        });
        Some(placed.collect())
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
            let look = clip.posed_look_at(at);
            let (sin, cos) = look.style.rotation.to_radians().sin_cos();
            let [wide, tall] = look.scale;
            return vec![Stand {
                rows: [
                    [cos * wide, -sin * tall, look.middle.x],
                    [sin * wide, cos * tall, look.middle.y],
                ],
            }];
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
