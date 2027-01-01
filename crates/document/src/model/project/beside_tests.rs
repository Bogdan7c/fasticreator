use super::*;
use crate::model::{
    pivot::PivotSpot,
    project::{ClipSpec, GapPolicy, LinkPolicy, TrackKind},
    ruler::{area_on_frame, frames_when_wrapped},
    shape::{Shape, ShapeKind},
    text::TextEdit,
    time::TimeRange,
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Имя, должность и город друг под другом, каждое на своей дорожке.
struct Card {
    project: Project,
    lines: [ClipId; 3],
}

impl Card {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let span = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
        let lines = [("Anna", -80.0), ("Mountain guide", 0.0), ("Lviv", 90.0)].map(|(text, y)| {
            let track = project.add_track(TrackKind::Text, "");
            let style = ClipStyle {
                pos_x: -300.0,
                pos_y: y,
                ..ClipStyle::default()
            };
            let spec = ClipSpec::text(text, text, span).with_style(style);
            project.add_clip(track, spec).unwrap()
        });
        Self { project, lines }
    }

    fn column() -> Self {
        let mut card = Self::new();
        // Имя растёт вниз: его верх на месте.
        let hold = TextEdit::Hold(Some(PivotSpot::LEFT.at_top()));
        card.project
            .edit_clip_text(card.lines[0], hold, &Knowledge::default())
            .unwrap();
        let lined = card.project.line_up(
            &card.lines,
            LineUp::Column,
            Time::ZERO,
            &Knowledge::default(),
        );
        assert_eq!(lined, Ok(EditOutcome::Changed));
        card
    }

    fn area(&self, line: usize) -> LaidArea {
        area_on_frame(
            &self.project,
            &[self.lines[line]],
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap()
    }

    fn gap(&self, upper: usize) -> f32 {
        Side::Below.gap_between(&self.area(upper), &self.area(upper + 1))
    }

    fn write(&mut self, line: usize, text: &str) {
        let edit = TextEdit::Write(text.to_owned());
        self.project
            .edit_clip_text(self.lines[line], edit, &Knowledge::default())
            .unwrap();
    }
}

#[test]
fn a_column_makes_the_gaps_equal_and_leaves_the_first_line() {
    let (before, after) = (Card::new(), Card::column());
    assert!((before.gap(0) - before.gap(1)).abs() > 5.0);
    assert!((after.gap(0) - after.gap(1)).abs() < 0.01);
    let own = after.project.clip(after.lines[2]).unwrap().beside();
    assert_eq!(own.unwrap().pieces, [after.lines[1]]);
}

/// Имя стало двумя строками: всё, что под ним, съехало вниз, и просветы прежние.
#[test]
fn a_line_that_grows_pushes_everything_below_it() {
    let mut card = Card::column();
    let (gap, top, last) = (card.gap(0), card.area(0), card.area(2));
    card.write(0, "Anna\nPetrovskaya");
    let grown = card.area(0).size.y - top.size.y;
    assert!(grown > 30.0);
    assert!((card.gap(0) - gap).abs() < 0.01 && (card.gap(1) - gap).abs() < 0.01);
    let moved = card.area(2).center.y - last.center.y;
    assert!((moved - grown).abs() < 0.01, "{moved} вместо {grown}");
    // Поперёк ряда клип стоит, где стоял.
    assert!((card.area(2).center.x - last.center.x).abs() < 0.01);
}

/// Плашка, которая обнимает строки, растёт вместе с ними.
#[test]
fn a_plate_hugs_the_whole_column() {
    let mut card = Card::column();
    let span = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
    let track = card.project.add_track(TrackKind::Text, "Plate");
    let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span);
    let plate = card.project.add_clip(track, plate).unwrap();
    let frames = frames_when_wrapped(
        &card.project,
        plate,
        &card.lines,
        Time::ZERO,
        &Knowledge::default(),
    )
    .unwrap();
    card.project
        .wrap_titles(
            plate,
            &card.lines,
            frames,
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let area = |card: &Card| {
        area_on_frame(&card.project, &[plate], Time::ZERO, &Knowledge::default()).unwrap()
    };
    let bottom = |area: LaidArea| area.center.y + area.size.y / 2.0;
    let before = (bottom(area(&card)), bottom(card.area(2)));
    card.write(0, "Anna\nPetrovskaya");
    let after = (bottom(area(&card)), bottom(card.area(2)));
    assert!(after.1 > before.1 + 30.0);
    let margins = [before.0 - before.1, after.0 - after.1];
    assert!((margins[0] - margins[1]).abs() < 0.5, "{margins:?}");
}

/// Отпустили — клип остаётся там, где его видели, и за соседом больше не ходит.
#[test]
fn a_released_line_stays_where_it_was_seen() {
    let mut card = Card::column();
    let before = card.area(1);
    card.project
        .set_clip_beside(card.lines[1], None, Time::ZERO, &Knowledge::default())
        .unwrap();
    assert!((card.area(1).center.y - before.center.y).abs() < 0.01);
    card.write(0, "Anna\nPetrovskaya");
    assert!((card.area(1).center.y - before.center.y).abs() < 0.01);
}

#[test]
fn nobody_stands_behind_the_one_who_stands_behind_them() {
    let mut card = Card::column();
    let [name, _, city] = card.lines;
    assert!(card.project.neighbours_for(name).is_empty());
    let beside = Beside {
        pieces: vec![city],
        side: Side::Below,
        gap: 0.0,
    };
    let refused =
        card.project
            .set_clip_beside(name, Some(beside), Time::ZERO, &Knowledge::default());
    assert_eq!(refused, Err(ClipOpError::ParentRejected));
}

/// Копия столбика стоит за своей копией, а не за оригиналом. Удалённый сосед отпускает.
#[test]
fn copies_and_deletions_keep_the_line_sound() {
    let mut card = Card::column();
    let copied = card.project.copy_clip_fragment(&card.lines).unwrap();
    let copies = card
        .project
        .paste_clip_fragment(&copied, secs(5.0), LinkPolicy::PreserveLinks)
        .unwrap();
    let beside = |project: &Project, id: ClipId| {
        let own = project.clip(id).unwrap().beside();
        own.map(|own| own.pieces.clone())
    };
    let behind = copies.iter().filter_map(|id| beside(&card.project, *id));
    assert!(behind.flatten().all(|piece| copies.contains(&piece)));
    let folded = card
        .project
        .fold_into_compound(
            &card.lines,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let content = card
        .project
        .opened_at(crate::model::project::SequenceId::Compound(folded.compound))
        .unwrap();
    assert_eq!(beside(&content, card.lines[1]), Some(vec![card.lines[0]]));
    let mut content = content;
    content
        .delete_clips(
            &[card.lines[0]],
            GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    content.tie_together(&Knowledge::default());
    assert_eq!(beside(&content, card.lines[1]), None);
}

/// Рука тянет клип: он идёт за ней в обе стороны, а вдоль ряда при этом меняется просвет. Дальше сосед
/// растёт, и новый просвет держится.
#[test]
fn a_dragged_line_changes_its_gap() {
    let mut card = Card::column();
    let (gap, id) = (card.gap(0), card.lines[1]);
    let sights = card.project.sights_of(id, &Knowledge::default());
    let clip = card.project.clip(id).unwrap();
    let mut wanted = clip.shown_style_at(Time::ZERO, &sights);
    wanted.pos_x += 50.0;
    wanted.pos_y += 30.0;
    let own = clip.knobs_for_shown(&wanted, Time::ZERO, &sights);
    card.project
        .set_clip_style(id, own, &Knowledge::default())
        .unwrap();
    let clip = card.project.clip(id).unwrap();
    let shown = clip.shown_style_at(
        Time::ZERO,
        &card.project.sights_of(id, &Knowledge::default()),
    );
    assert!((shown.pos_x - wanted.pos_x).abs() < 0.01);
    assert!((shown.pos_y - wanted.pos_y).abs() < 0.01);
    card.write(0, "Anna\nPetrovskaya");
    assert!((card.gap(0) - gap - 30.0).abs() < 0.01);
}

/// Увеличение на месте просвет не меняет: растёт клип в сторону от соседа.
#[test]
fn a_scaled_line_keeps_its_gap() {
    let mut card = Card::column();
    let gap = card.gap(0);
    let mut style = card.project.clip(card.lines[1]).unwrap().style().clone();
    crate::model::keyframe::StyleParameter::Scale.write(&mut style, 200.0);
    card.project
        .set_clip_style(card.lines[1], style, &Knowledge::default())
        .unwrap();
    assert!((card.gap(0) - gap).abs() < 0.01);
}

/// Среднюю строку удалили: последняя встала за первой с тем же просветом. Удалили и первую — осталась,
/// где была.
#[test]
fn a_line_closes_over_a_deleted_one() {
    let mut card = Card::column();
    let gap = card.gap(0);
    let delete = |card: &mut Card, line: usize| {
        let clips = [card.lines[line]];
        card.project
            .delete_clips(
                &clips,
                GapPolicy::Keep,
                LinkPolicy::IgnoreLinks,
                &Knowledge::default(),
            )
            .unwrap();
        card.project.tie_together(&Knowledge::default());
    };
    delete(&mut card, 1);
    let now = Side::Below.gap_between(&card.area(0), &card.area(2));
    assert!((now - gap).abs() < 0.01, "{now} вместо {gap}");
    let before = card.area(2);
    delete(&mut card, 0);
    assert!((card.area(2).center.y - before.center.y).abs() < 0.01);
    assert_eq!(card.project.clip(card.lines[2]).unwrap().beside(), None);
}

impl Card {
    /// Плашка под названными строками; она их обнимает.
    fn plate(&mut self, lines: &[usize]) -> ClipId {
        let span = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
        let track = self.project.add_track(TrackKind::Text, "Plate");
        let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span);
        let plate = self.project.add_clip(track, plate).unwrap();
        let titles: Vec<_> = lines.iter().map(|line| self.lines[*line]).collect();
        let frames = frames_when_wrapped(
            &self.project,
            plate,
            &titles,
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
        self.project
            .wrap_titles(plate, &titles, frames, Time::ZERO, &Knowledge::default())
            .unwrap();
        plate
    }

    fn shift(&mut self, clip: ClipId, by: (f32, f32)) {
        let mut style = self.project.clip(clip).unwrap().style().clone();
        style.pos_x += by.0;
        style.pos_y += by.1;
        self.project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }
}

/// Плашка несёт одно имя, а должность стоит за именем сама. Плашку сдвинули и увеличили — просвет прежний.
#[test]
fn a_line_follows_a_neighbour_that_someone_else_carries() {
    let mut card = Card::column();
    let gap = card.gap(0);
    let plate = card.plate(&[0]);
    assert!((card.gap(0) - gap).abs() < 0.01);
    let before = card.area(1);
    card.shift(plate, (40.0, -60.0));
    assert!((card.gap(0) - gap).abs() < 0.01);
    assert!((card.area(1).center.y - before.center.y + 60.0).abs() < 0.01);
    // И наоборот: едет должность, а имя стоит.
    let mut card = Card::column();
    let plate = card.plate(&[1]);
    card.shift(plate, (40.0, -60.0));
    assert!((card.gap(0) - gap).abs() < 0.01);
}

/// Плашка со столбиком внутри едет вся, и просветы от этого не меняются.
#[test]
fn a_plate_carries_the_whole_column() {
    let mut card = Card::column();
    let (gap, before) = (card.gap(0), card.area(2));
    let plate = card.plate(&[0, 1, 2]);
    card.shift(plate, (100.0, -50.0));
    assert!((card.gap(0) - gap).abs() < 0.01 && (card.gap(1) - gap).abs() < 0.01);
    assert!((card.area(2).center.x - before.center.x - 100.0).abs() < 0.01);
    assert!((card.area(2).center.y - before.center.y + 50.0).abs() < 0.01);
}

/// Две плашки со своими именами стоят в ряд: первое имя выросло, вторая плашка со своим именем отъехала.
#[test]
fn plates_stand_in_a_line_with_what_they_carry() {
    let mut card = Card::new();
    let (first, second) = (card.plate(&[0]), card.plate(&[2]));
    assert_eq!(
        card.project.line_up(
            &[first, second],
            LineUp::Column,
            Time::ZERO,
            &Knowledge::default()
        ),
        Ok(EditOutcome::Changed)
    );
    let plates = |card: &Card| {
        [first, second].map(|id| {
            area_on_frame(&card.project, &[id], Time::ZERO, &Knowledge::default()).unwrap()
        })
    };
    let gap = |card: &Card| {
        let [upper, lower] = plates(card);
        Side::Below.gap_between(&upper, &lower)
    };
    let (before, name) = (gap(&card), card.area(2));
    card.write(0, "Anna\nPetrovskaya");
    assert!((gap(&card) - before).abs() < 0.01);
    assert!(card.area(2).center.y > name.center.y + 10.0);
}

/// Вторая плашка ряда растёт вместе со своим именем, и имя остаётся посреди неё: место титра считают с той же плашкой, которую видно.
#[test]
fn a_title_stays_in_the_middle_of_its_plate_in_a_line() {
    let mut card = Card::new();
    let (first, second) = (card.plate(&[0]), card.plate(&[2]));
    let lined = card.project.line_up(
        &[first, second],
        LineUp::Column,
        Time::ZERO,
        &Knowledge::default(),
    );
    assert_eq!(lined, Ok(EditOutcome::Changed));
    let away = |card: &Card| {
        let plate = area_on_frame(&card.project, &[second], Time::ZERO, &Knowledge::default());
        card.area(2).center.minus(plate.unwrap().center)
    };
    let before = away(&card);
    card.write(2, "Lviv\nand everything around it");
    let drift = away(&card).minus(before).length();
    assert!(drift < 0.5, "имя ушло с плашки на {drift}");
}

/// Кругов не предлагают: плашка не встаёт за своим титром, а титр не едет на том, кто стоит за ним.
#[test]
fn nobody_leans_on_themselves_through_a_plate() {
    let mut card = Card::column();
    let plate = card.plate(&[0]);
    let [name, role, _] = card.lines;
    let offered = card.project.neighbours_for(plate);
    assert!(offered.iter().all(|clip| clip.id() != name));
    assert!(card.project.can_belong(role, name));
    assert!(!card.project.can_belong(name, role));
    // Столбик целиком такой плашке отдать можно.
    assert!(card.project.can_adopt(&card.lines, plate));
}

/// Плашка обнимает город и сама стоит за именем, а город стоит за должностью: круг. Отдали плашке и должность — город едет вместе с ней, и круга больше нет.
/// Руками к такому не прийти, но такого родителя предлагают и тогда.
#[test]
fn a_parent_that_undoes_the_circle_is_offered() {
    let mut card = Card::new();
    let plate = card.plate(&[2]);
    let [name, role, city] = card.lines;
    let below = |clip| Beside {
        pieces: vec![clip],
        side: Side::Below,
        gap: 10.0,
    };
    card.project
        .set_clip_beside(city, Some(below(role)), Time::ZERO, &Knowledge::default())
        .unwrap();
    card.project.clip_mut(plate).unwrap().beside = Some(below(name));
    assert!(
        card.project
            .circle_around(card.project.clip(city).unwrap())
            .is_some()
    );
    assert!(card.project.can_belong(role, plate));
    let offered = card.project.parents_for(role);
    assert!(offered.iter().any(|clip| clip.id() == plate));
}

/// Плашка обнимает титр, который едет за другим, и сама стоит в ряду. Место ей даёт титр, а не ряд.
#[test]
fn a_plate_that_catches_a_stranger_is_not_lined_up() {
    let mut card = Card::new();
    let carrier = card.plate(&[2]);
    let [name, _, city] = card.lines;
    // Титр уже принадлежит `carrier`, поэтому вторая плашка ловит его по кадру.
    let catcher = card.plate(&[2]);
    let beside = Beside {
        pieces: vec![name],
        side: Side::Below,
        gap: 300.0,
    };
    let _ = card
        .project
        .set_clip_beside(catcher, Some(beside), Time::ZERO, &Knowledge::default());
    let inside = |card: &Card| {
        let plate =
            area_on_frame(&card.project, &[catcher], Time::ZERO, &Knowledge::default()).unwrap();
        plate.center.minus(card.area(2).center).length()
    };
    assert!(inside(&card) < 1.0);
    card.shift(carrier, (0.0, 70.0));
    assert!(inside(&card) < 1.0);
    assert!(card.project.clip(city).unwrap().belonging().is_some());
}
