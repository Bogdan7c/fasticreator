//! Картинка плитки движения: маленький клип или пять букв движутся так же, как двигались бы
//! настоящие.
use super::audition;
use crate::{
    config::AppConfig,
    model::{
        motion::{Actor, MotionKind, MotionPlace, Pose, Subject, TextUnit},
        settings::ProjectSettings,
        time::{TICKS_PER_SECOND, Time},
    },
    theme::shape::CONTROL_RADIUS,
};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, epaint::RectShape};

/// Какая доля плитки занята нарисованным клипом.
const CLIP_SHARE: f32 = 0.42;
/// Насколько пройдено движение на стоящей плитке: по нему оно и узнаётся.
const STILL_SHARE: f64 = 0.3;
/// Длина воображаемого клипа, которому принадлежит движение на плитке.
const CLIP: Time = Time::from_ticks(TICKS_PER_SECOND * 5);

/// Буквы на плитке: два слова.
const WORDS: [usize; 5] = [0, 0, 1, 1, 1];
const LETTER: Vec2 = Vec2::new(8.0, 13.0);
const LETTER_GAP: f32 = 3.0;
const WORD_GAP: f32 = 6.0;

/// `playing` — сколько секунд мышь стоит на плитке.
pub(super) fn paint(
    painter: &Painter,
    place: Rect,
    (kind, subject): (&MotionKind, Subject),
    playing: Option<f64>,
    config: &AppConfig,
) {
    let theme = &config.theme;
    painter.rect_filled(place, CONTROL_RADIUS, theme.field_bg);
    let moment = playing.map_or_else(
        || still_moment(kind),
        |seconds| audition::moment(kind, seconds, CLIP),
    );
    // Где всё встанет: без этого по стоящей плитке не понять, куда движение ведёт.
    let trace = Stroke::new(1.0, theme.border_control);
    let ink = theme.text_primary;
    if subject == Subject::Letters {
        for part in letters(place) {
            painter.add(Shape::closed_line(part.corners(&Pose::REST), trace));
        }
        let units = kind.letter_poses_at(moment, CLIP, |unit| match unit {
            TextUnit::Letter => WORDS.len(),
            TextUnit::Word => 2,
            TextUnit::Line | TextUnit::Whole => 1,
        });
        for (index, letter) in letters(place).into_iter().enumerate() {
            let pose = units.first().map(|unit| {
                let (at, center) = match unit.unit {
                    TextUnit::Letter => (index, letter.center),
                    TextUnit::Word => (WORDS[index], word_center(place, WORDS[index])),
                    TextUnit::Line | TextUnit::Whole => (0, place.center()),
                };
                (unit.poses.get(at).copied().unwrap_or(Pose::REST), center)
            });
            let (pose, around) = pose.unwrap_or((Pose::REST, letter.center));
            letter.around(around).paint(painter, &pose, ink);
        }
        return;
    }
    let clip = Part {
        center: place.center(),
        size: place.size() * CLIP_SHARE,
        around: place.center(),
        measure: place.size(),
    };
    painter.add(Shape::closed_line(clip.corners(&Pose::REST), trace));
    let actor = Actor::new(subject, ProjectSettings::default().frame_size());
    clip.paint(painter, &kind.pose_at(moment, CLIP, actor), ink);
}

/// Прямоугольник, который движется как одно целое.
#[derive(Clone, Copy)]
struct Part {
    center: Pos2,
    size: Vec2,
    /// Вокруг чего он растёт и вертится.
    around: Pos2,
    /// От чего считаются проценты сдвига.
    measure: Vec2,
}

impl Part {
    fn around(self, around: Pos2) -> Self {
        Self { around, ..self }
    }

    fn corners(&self, pose: &Pose) -> Vec<Pos2> {
        let turn = egui::emath::Rot2::from_angle(pose.rotation.to_radians());
        let shift = self.measure * Vec2::new(pose.x, pose.y) / 100.0;
        let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
        let corner = |(x, y): (f32, f32)| {
            let own = self.center + self.size * Vec2::new(x, y) - self.around;
            self.around + shift + turn * (own * (pose.scale / 100.0))
        };
        corners.map(corner).to_vec()
    }

    fn paint(&self, painter: &Painter, pose: &Pose, ink: Color32) {
        let color = ink.gamma_multiply(pose.opacity / 100.0);
        let corners = self.corners(pose);
        // Шире самой фигуры мягкий край не бывает: она бы рассыпалась.
        let blur = self.measure.y * pose.blur / 100.0;
        let blur = blur.min(self.size.min_elem() * pose.scale / 200.0);
        // Мягкий край egui рисует только прямым прямоугольникам: повёрнутый остаётся чётким.
        if blur > 0.5 && pose.rotation == 0.0 {
            let place = Rect::from_points(&corners);
            painter.add(RectShape::filled(place, 0.0, color).with_blur_width(blur * 2.0));
            return;
        }
        painter.add(Shape::convex_polygon(corners, color, Stroke::NONE));
    }
}

fn letters(place: Rect) -> Vec<Part> {
    let count = WORDS.len() as f32;
    let width = LETTER.x * count + LETTER_GAP * (count - 1.0) + WORD_GAP;
    let left = place.center().x - width / 2.0;
    let letters = WORDS.iter().enumerate().map(|(index, word)| {
        let x = left
            + (LETTER.x + LETTER_GAP) * index as f32
            + WORD_GAP * *word as f32
            + LETTER.x / 2.0;
        let center = Pos2::new(x, place.center().y);
        Part {
            center,
            size: LETTER,
            around: center,
            // У титра проценты считаются от кегля.
            measure: Vec2::splat(LETTER.y),
        }
    });
    letters.collect()
}

fn word_center(place: Rect, word: usize) -> Pos2 {
    let letters = letters(place);
    let own = letters.iter().zip(WORDS).filter(|(_, own)| *own == word);
    let places: Vec<Pos2> = own.map(|(letter, _)| letter.center).collect();
    Rect::from_points(&places).center()
}

/// Миг, по которому движение узнают, пока оно не играет.
fn still_moment(kind: &MotionKind) -> Time {
    let part = |length: Time, share: f64| {
        Time::try_from_secs_f64(length.as_secs_f64() * share).unwrap_or(Time::ZERO)
    };
    match (kind.place(), kind.length()) {
        (MotionPlace::In, Some(length)) => part(length, STILL_SHARE),
        (MotionPlace::Out, Some(length)) => {
            // Уход к концу разгоняется: узнаётся он раньше, чем пройдёт три четверти пути.
            Time::from_ticks(CLIP.ticks() - part(length, 1.0 - STILL_SHARE).ticks())
        }
        _ => part(CLIP, STILL_SHARE),
    }
}
