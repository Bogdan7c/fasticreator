//! Вырезанные предметы: заказ движку из того, что показал человек, и рецепта, которым считают.
use crate::model::{
    mask::{
        ClueSide, FixAction, FixFigure, FixStroke, MaskObject, MaskParameter, MaskValues,
        ObjectEdge, ObjectFix,
    },
    time::Time,
};
use media_engine::{
    cutouts::{Clue, Hint, Reading, Side},
    time::MediaTime,
    timeline::{
        Band, Cutout, CutoutShelf, Does, EdgeCare, Figure, FixedShape, Inside, Line, Mark,
        ObjectMask, Start, Takes,
    },
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// Чем и как подробно вырезать. Одинаков для всего монтажа и приходит из настроек; экспорт в своём процессе
/// получает его вместе с заданием, иначе искал бы другие маски.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CutoutRecipe {
    /// Папка сети, которая держит предмет.
    pub(crate) follower: PathBuf,
    /// Папка сети мягкого края.
    pub(crate) edge: PathBuf,
    /// Короткая сторона кадра, в котором смотрят на край.
    pub(crate) detail: u32,
    /// Ширина полосы у чёткого и мягкого края и отдельно у волос, в долях короткой стороны кадра.
    pub(crate) soft_reach: f32,
    pub(crate) hair_reach: f32,
    /// Чёткость режима Hard: от нуля до единицы.
    pub(crate) hardness: f32,
    /// Сколько секунд одна правка перетекает в соседнюю.
    pub(crate) fix_blend: f32,
}

/// Файл клипа, из которого вырезают.
#[derive(Clone, Debug)]
pub(super) struct Footage {
    pub(super) source: PathBuf,
    pub(super) profile: Option<color::Profile>,
    pub(super) recipe: Arc<CutoutRecipe>,
    pub(super) shelf: CutoutShelf,
}

impl Footage {
    /// Заказ на вырезанный предмет: показ человека и все правки, каждая на своём кадре. `None` — подсказка из файла
    /// проекта испорчена: предмета она не называет.
    pub(super) fn takes(&self, object: &MaskObject) -> Option<Takes> {
        let take = |at, start| Arc::new(self.take(object.edge, at, start));
        let shown = take(object.shown_at, Start::Hint(hint_of(object)?));
        let fixes = object.fixes.iter();
        let mut takes: Vec<_> = fixes
            .map(|fix| take(fix.at, Start::Fixed(Arc::new(fixed_shape(fix)))))
            .collect();
        // Кадр показа поправили — значит, правда теперь в правке.
        if !object.is_shown_frame_fixed() {
            takes.push(shown.clone());
        }
        let blend = MediaTime::from_secs_f64(f64::from(self.recipe.fix_blend));
        Some(Takes::new(takes)?.picked_as(shown).blended(blend))
    }

    fn take(&self, edge: ObjectEdge, at: Time, start: Start) -> Cutout {
        let recipe = &self.recipe;
        let (reach, inside) = match edge {
            ObjectEdge::Hard | ObjectEdge::Soft => (recipe.soft_reach, Inside::Solid),
            ObjectEdge::Hair => (recipe.hair_reach, Inside::Gaps),
        };
        Cutout {
            source: self.source.clone(),
            profile: self.profile,
            at: super::timeline::to_media_time(at),
            start,
            follower: recipe.follower.clone(),
            edge: Some(EdgeCare {
                model: recipe.edge.clone(),
                band: Band { reach, inside },
                detail: recipe.detail,
            }),
            shelf: self.shelf.clone(),
        }
    }

    /// Он же на экране: `values` — ручки маски. Их меняют, ничего не пересчитывая.
    pub(super) fn cut_out(&self, object: &MaskObject, values: &MaskValues) -> Option<ObjectMask> {
        let share = |parameter| f64::from(values.get(parameter)) / 100.0;
        Some(ObjectMask {
            takes: self.takes(object)?,
            crispness: match object.edge {
                ObjectEdge::Hard => f64::from(self.recipe.hardness),
                ObjectEdge::Soft | ObjectEdge::Hair => 0.0,
            },
            quiet: share(MaskParameter::CalmEdge),
            clean: share(MaskParameter::CleanColor),
        })
    }
}

/// Правка на языке движка.
fn fixed_shape(fix: &ObjectFix) -> FixedShape {
    let mark = |stroke: &FixStroke| Mark {
        does: match stroke.action {
            FixAction::Add => Does::Add,
            FixAction::Remove => Does::Remove,
            FixAction::Hair => Does::Look,
        },
        figure: match stroke.figure {
            FixFigure::Brush { reach } => Figure::Stroke { reach },
            FixFigure::Pulled { snap } if snap > 0.0 => Figure::Area {
                line: Line::Snaps { reach: snap },
            },
            FixFigure::Pulled { .. } => Figure::Area { line: Line::Exact },
        },
        points: stroke.points.clone(),
    };
    FixedShape {
        side: fix.shape.side(),
        shares: fix.shape.shares().to_vec(),
        marks: fix.strokes.iter().map(mark).collect(),
    }
}

/// Подсказка на языке сети. `None` — предмет не назван.
pub(crate) fn hint_of(object: &MaskObject) -> Option<Hint> {
    let clues: Vec<Clue> = object
        .clues
        .iter()
        .map(|clue| Clue {
            at: clue.at,
            side: match clue.side {
                ClueSide::Object => Side::Object,
                ClueSide::Extra => Side::Extra,
            },
        })
        .collect();
    let hint = Hint::new(object.frame, &clues)?;
    let reading = object.reading.and_then(Reading::from_number);
    Some(reading.map_or(hint, |reading| hint.read_as(reading)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        mask::{ObjectClue, SeenCells},
        time::TimeRange,
    };

    /// Ползунки края меняют только показ: заказ на счёт от них не меняется, иначе сеть работала бы заново.
    #[test]
    fn edge_sliders_reach_the_picture_without_a_new_count() {
        let footage = Footage {
            source: "dog.mp4".into(),
            profile: None,
            recipe: Arc::default(),
            shelf: CutoutShelf::new(PathBuf::from("shelf")),
        };
        let clue = ObjectClue {
            at: [0.5; 2],
            side: ClueSide::Object,
        };
        let object = MaskObject {
            shown_at: Time::ZERO,
            frame: None,
            clues: vec![clue],
            reading: None,
            edge: ObjectEdge::Soft,
            fixes: Vec::new(),
        };
        let usual = footage.cut_out(&object, &MaskValues::default()).unwrap();
        assert_eq!((usual.quiet, usual.clean), (1.0, 1.0));
        let values = MaskValues::default()
            .with(MaskParameter::CalmEdge, 30.0)
            .with(MaskParameter::CleanColor, 0.0);
        let tuned = footage.cut_out(&object, &values).unwrap();
        assert!((tuned.quiet - 0.3).abs() < 1e-6 && tuned.clean == 0.0);
        assert_eq!(tuned.takes, usual.takes);
    }

    #[test]
    fn a_fixed_frame_is_a_take_of_its_own_and_replaces_the_picked_one() {
        let footage = Footage {
            source: "dog.mp4".into(),
            profile: None,
            recipe: Arc::default(),
            shelf: CutoutShelf::new(PathBuf::from("shelf")),
        };
        let shape = SeenCells::new(2, vec![0, 255, 0, 255]).unwrap();
        let stroke = |figure| FixStroke {
            action: FixAction::Remove,
            figure,
            points: vec![[0.5; 2]],
        };
        let mut object = MaskObject {
            shown_at: Time::from_ticks(5_000),
            frame: Some([0.0, 0.0, 1.0, 1.0]),
            clues: Vec::new(),
            reading: None,
            edge: ObjectEdge::Soft,
            fixes: Vec::new(),
        };
        let frame = |start: i64| {
            let end = Time::from_ticks(start + 100);
            TimeRange::new(Time::from_ticks(start), end).unwrap()
        };
        let starts = |object: &MaskObject| {
            let takes = footage.takes(object).unwrap();
            let starts = takes
                .all()
                .iter()
                .map(|take| (take.at.ticks(), take.start.clone()));
            starts.collect::<Vec<_>>()
        };
        let pulled = stroke(FixFigure::Pulled { snap: 0.0 });
        object.add_stroke(frame(9_000), shape.clone(), pulled);
        let known = starts(&object);
        assert_eq!((known[0].0, known[1].0), (5_000, 9_000));
        assert!(matches!(known[0].1, Start::Hint(_)));
        // Длина перехода между правками приходит из настроек.
        let mut slower = footage.clone();
        slower.recipe = Arc::new(CutoutRecipe {
            fix_blend: 2.0,
            ..CutoutRecipe::clone(&footage.recipe)
        });
        assert_ne!(slower.takes(&object), footage.takes(&object));
        let Start::Fixed(fixed) = &known[1].1 else {
            panic!("правка потерялась");
        };
        assert_eq!(
            (fixed.side, fixed.shares.as_slice()),
            (2, &[0, 255, 0, 255][..])
        );
        assert_eq!(fixed.marks[0].does, Does::Remove);
        assert_eq!(fixed.marks[0].figure, Figure::Area { line: Line::Exact });
        let brush = stroke(FixFigure::Brush { reach: 0.1 });
        object.add_stroke(frame(4_950), shape, brush);
        let known = starts(&object);
        assert_eq!(known.len(), 2);
        assert!(
            known
                .iter()
                .all(|(_, start)| matches!(start, Start::Fixed(_)))
        );
    }
}
