//! Картинка плитки движения: маленький клип или пять букв движутся так же, как двигались бы
//! настоящие.
use super::audition;
use crate::widgets::physics_art;
use crate::{
    config::AppConfig,
    model::{
        motion::{Actor, MotionKind, MotionPlace, Pose, Subject, TextUnit},
        physics::PhysicsRole,
        settings::ProjectSettings,
        time::{TICKS_PER_SECOND, Time},
    },
    theme::shape::CONTROL_RADIUS,
};
use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, epaint::RectShape,
};

/// Какая доля плитки занята нарисованным клипом.
const CLIP_SHARE: f32 = 0.42;
/// Насколько пройдено движение на стоящей плитке: по нему оно и узнаётся.
const STILL_SHARE: f64 = 0.3;
const STILL_LINE: f32 = 0.7;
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
            TextUnit::Line | TextUnit::Whole | TextUnit::Part | TextUnit::Copy => 1,
        });
        for (index, letter) in letters(place).into_iter().enumerate() {
            let pose = units.first().map(|unit| {
                let (at, center) = match unit.unit {
                    TextUnit::Letter => (index, letter.center),
                    TextUnit::Word => (WORDS[index], word_center(place, WORDS[index])),
                    TextUnit::Line | TextUnit::Whole | TextUnit::Part | TextUnit::Copy => {
                        (0, place.center())
                    }
                };
                (unit.poses.get(at).copied().unwrap_or(Pose::REST), center)
            });
            let (pose, around) = pose.unwrap_or((Pose::REST, letter.center));
            letter.around(around).paint(painter, &pose, ink);
        }
        return;
    }
    let actor = Actor::new(subject, ProjectSettings::default().frame_size());
    let pose = kind.pose_at(moment, CLIP, actor);
    if matches!(kind, MotionKind::Move { movement, .. } if movement.pose.drawn < Pose::REST.drawn) {
        // На стоящей плитке линия нарисована больше чем наполовину: по огрызку её не узнать.
        let share = playing.map_or(STILL_LINE, |_| pose.drawn / 100.0);
        draw_line(painter, place, share, (trace, ink));
        return;
    }
    let clip = Part {
        center: place.center(),
        size: place.size() * CLIP_SHARE,
        around: place.center(),
        measure: place.size(),
    };
    painter.add(Shape::closed_line(clip.corners(&Pose::REST), trace));
    clip.paint(painter, &pose, ink);
}

/// Плитка физики: тело падает и отскакивает, а препятствие стоит, пока об него стукаются.
pub(super) fn paint_fall(
    painter: &Painter,
    place: Rect,
    role: PhysicsRole,
    playing: Option<f64>,
    config: &AppConfig,
) {
    /// Одно падение вместе с отскоками, в секундах, и что видно на стоящей плитке.
    const LOOP: f64 = 1.6;
    const STILL: f64 = 0.28;
    /// Ускорение в высотах пути за секунду в квадрате и доля скорости после удара.
    const PULL: f64 = 9.0;
    const BOUNCE: f64 = 0.5;
    let theme = &config.theme;
    painter.rect_filled(place, CONTROL_RADIUS, theme.field_bg);
    let seconds = playing.unwrap_or_default() as f32;
    let room = place.shrink2(place.size() * Vec2::new(0.24, 0.2));
    match role {
        PhysicsRole::Cloth => return physics_art::flag(painter, room, seconds, theme.text_primary),
        PhysicsRole::Brittle => {
            return physics_art::shatter(painter, room, seconds, theme.text_primary);
        }
        PhysicsRole::Link(link) => {
            return physics_art::link(painter, room, link, seconds, theme.text_primary);
        }
        _ => {}
    }
    let side = place.height() * 0.24;
    let floor = place.bottom() - place.height() * 0.16;
    let ink = theme.text_primary;
    let mut left = playing.map_or(STILL, |seconds| seconds % LOOP);
    // Свободное падение по отрезкам между ударами: высота в долях всего пути.
    let (mut speed, mut height) = (0.0, 1.0);
    let height = loop {
        let root: f64 = speed * speed + 2.0 * PULL * height;
        let hit = (speed + root.sqrt()) / PULL;
        if left < hit {
            break height + speed * left - PULL * left * left / 2.0;
        }
        left -= hit;
        speed = (PULL * hit - speed) * BOUNCE;
        height = 0.0;
        if speed < 0.2 {
            break 0.0;
        }
    };
    let is_solid = role != PhysicsRole::Obstacle;
    let ground = Rect::from_min_max(Pos2::new(place.left(), floor), place.right_bottom());
    // Главное на плитке — тот, о ком она: второй нарисован бледнее.
    let shade = |is_main: bool| {
        if is_main {
            ink
        } else {
            ink.gamma_multiply(0.35)
        }
    };
    let low = CornerRadius {
        sw: CONTROL_RADIUS as u8,
        se: CONTROL_RADIUS as u8,
        ..CornerRadius::ZERO
    };
    painter.rect_filled(ground, low, shade(!is_solid));
    if role == PhysicsRole::Inside {
        // Рамка графики, из которой предмет падает наружу.
        let frame = Rect::from_center_size(
            Pos2::new(place.center().x, place.top() + side * 1.1),
            Vec2::new(side * 2.6, side * 1.7),
        );
        let edge = Stroke::new(1.0, ink.gamma_multiply(0.6));
        painter.rect_stroke(frame, 2.0, edge, StrokeKind::Inside);
    }
    let way = floor - place.top() - side * 1.4;
    let bottom = floor - height as f32 * way;
    let body = Rect::from_min_size(
        Pos2::new(place.center().x - side / 2.0, bottom - side),
        Vec2::splat(side),
    );
    if role == PhysicsRole::Soft {
        physics_art::squashed(painter, body, height as f32, ink);
    } else {
        painter.rect_filled(body, 1.0, shade(is_solid));
    }
}

/// Стрелка, от которой нарисована доля `share`.
fn draw_line(painter: &Painter, place: Rect, share: f32, (trace, ink): (Stroke, Color32)) {
    const STEPS: u8 = 24;
    const WIDTH: f32 = 2.5;
    const HEAD: f32 = 7.0;
    const HEAD_ANGLE: f32 = 0.6;
    let half = place.size() * Vec2::new(0.32, 0.24);
    let point = |share: f32| {
        let across = share * 2.0 - 1.0;
        let down = (share * std::f32::consts::PI).cos();
        place.center() + half * Vec2::new(across, down)
    };
    let course = |share: f32| {
        let step = share / f32::from(STEPS);
        (0..=STEPS)
            .map(|index| point(f32::from(index) * step))
            .collect()
    };
    painter.add(Shape::line(course(1.0), trace));
    if share <= 0.0 {
        return;
    }
    let stroke = Stroke::new(WIDTH, ink);
    painter.add(Shape::line(course(share), stroke));
    let nose = point(share);
    // Направление берут чуть позади кончика: в самой точке его ещё нет.
    let back = (point((share - 0.05).max(0.0)) - nose).normalized() * HEAD;
    for angle in [HEAD_ANGLE, -HEAD_ANGLE] {
        let side = egui::emath::Rot2::from_angle(angle) * back;
        painter.line_segment([nose, nose + side], stroke);
    }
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
