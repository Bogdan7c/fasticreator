//! Программа показывает предмет точками кадра или рамкой, как человек щелчком: служба смотрит на кадр, ставит маску и рассказывает, что взяла.
use super::{
    objects::{Street, named, told},
    *,
};
use crate::{
    model::{
        effects::BuiltInEffect,
        ids::{ClipId, MaskId},
        mask::{
            ClueSide, FixAction, FixFigure, FixStroke, MaskObject, MaskOwner, MaskShape,
            MaskTemplate, ObjectEdge, ObjectFix, SeenCells,
        },
        project::MaskEdit,
        time::TICKS_PER_SECOND,
    },
    session::services::objects::{
        aim::fake::FakeSight,
        masks::{cut_out::CUT_OUT, pick::PICK},
    },
};

/// Под любой точкой — часть и вещь целиком, и предлагают вещь.
fn sight() -> FakeSight {
    let sight = FakeSight::default();
    sight.things.will_find(&[0.2, 0.6], 1);
    sight
}

fn point(x: f32, y: f32) -> Value {
    json!({ "at": { "x": x, "y": y } })
}

impl Street {
    /// Просьба о ролике, на который показали на первой секунде.
    fn pointing(&self, points: &[Value]) -> Value {
        json!({ "clip": named(self.clip), "at": "1s", "points": points })
    }

    fn picks(&self, input: Value) -> Value {
        let job = self.bench.orders(self.bench.owner, PICK, input);
        told(self.bench.ended(job))
    }

    /// Чем отказали: сразу или когда посмотрели.
    fn refuses(&self, input: Value) -> Refusal {
        match self.bench.acts(self.bench.owner, PICK, input) {
            Err(refusal) => refusal,
            Ok(placed) => {
                let job = JobId(placed["job"].as_u64().unwrap());
                match self.bench.ended(job) {
                    JobState::Failed { refusal } => refusal,
                    other => panic!("ждали отказ: {other:?}"),
                }
            }
        }
    }

    fn picked(&self) -> Vec<(MaskId, MaskObject)> {
        let document = self.bench.document();
        let masks = document.clip(self.clip).unwrap().all_masks();
        let objects = masks.filter_map(|(_, mask)| Some((mask.id(), mask.object()?.clone())));
        objects.collect()
    }

    fn edits_mask(&self, edit: MaskEdit) {
        let clip: ClipId = self.clip;
        self.bench
            .person(EditorCommand::EditClipMask { clip, edit });
    }
}

/// Одной точки хватает: взято предложенное, и сказано, из скольких его выбрали. `step` берёт часть или вещь крупнее, а дальше последнего не уходит. Отмена — одна.
#[test]
fn a_point_is_enough_and_the_size_can_be_chosen() {
    for (step, number) in [(0, 2), (-1, 1), (-9, 1), (9, 2)] {
        let street = Street::seeing(&sight());
        let before = street.bench.document();
        let mut input = street.pointing(&[point(0.0, 0.0)]);
        input["step"] = json!(step);
        let told = street.picks(input);
        assert_eq!((&told["number"], &told["of"]), (&json!(number), &json!(2)));
        let [(mask, object)] = &street.picked()[..] else {
            panic!("маска одна");
        };
        assert_eq!(told["mask"], format!("mask:{}", mask.value()));
        assert_eq!(object.reading, Some(number), "шаг {step}");
        let place = object.clues[0].at;
        assert!(place.iter().all(|side| (side - 0.5).abs() < 1e-3));
        // Вещь занимает середину картинки, и края её названы долями.
        let sides = told["sides"].as_array().unwrap();
        let sides: Vec<f64> = sides.iter().map(|side| side.as_f64().unwrap()).collect();
        assert!(sides[0] < 0.5 && sides[2] > 0.5, "{sides:?}");
        street.bench.undoes();
        assert_eq!(street.bench.document().tracks(), before.tracks());
        street.bench.quiet(CUT_OUT);
    }
}

/// Рамка и лишняя точка вместе — ясный вопрос, выбирать не из чего. Маска достаётся тому, кого назвали, и край у неё такой, какой просили.
#[test]
fn a_box_with_an_extra_point_goes_to_whom_it_was_meant() {
    for owner in ["clip", "silhouette", "effect"] {
        let street = Street::seeing(&sight());
        street.bench.person(EditorCommand::AddClipEffect {
            clip: street.clip,
            kind: BuiltInEffect::GaussianBlur.into(),
            placement: crate::model::creative::EffectPlacement::Last,
        });
        let document = street.bench.document();
        let effects = document.clip(street.clip).unwrap().effects().instances();
        let effect = effects.last().unwrap().id();
        let mut extra = point(96.0, 0.0);
        extra["side"] = json!("extra");
        let mut input = street.pointing(&[extra, point(0.0, 0.0)]);
        let from_right = json!({ "x": 480.0, "y": 270.0 });
        input["around"] = json!({ "from": from_right, "to": { "x": -480.0, "y": -270.0 } });
        input["edge"] = json!("hair");
        input["owner"] = match owner {
            "effect" => json!({ "effect": format!("effect:{}", effect.value()) }),
            simple => json!(simple),
        };
        let told = street.picks(input);
        assert_eq!(told["of"], 1, "вопрос ясный");
        let document = street.bench.document();
        let masks = document.clip(street.clip).unwrap().all_masks();
        let (whose, mask) = masks.last().unwrap();
        let expected = match owner {
            "clip" => MaskOwner::Clip,
            "silhouette" => MaskOwner::Silhouette,
            _ => MaskOwner::Effect(effect),
        };
        assert_eq!(whose, expected);
        let object = mask.object().unwrap();
        assert_eq!((object.edge, object.reading), (ObjectEdge::Hair, None));
        let frame = object.frame.unwrap();
        let wanted = [0.25, 0.25, 0.75, 0.75];
        let is_near = |(a, b): (&f32, &f32)| (a - b).abs() < 1e-3;
        assert!(frame.iter().zip(&wanted).all(is_near), "{frame:?}");
        let sides: Vec<ClueSide> = object.clues.iter().map(|clue| clue.side).collect();
        assert_eq!(sides, [ClueSide::Object, ClueSide::Extra]);
        street.bench.quiet(CUT_OUT);
    }
}

/// Поправка добавляет точку к той же маске и прежнего выбора не трогает. На другом кадре и на поправленном кистью точка ничего не значит, и сказано почему.
#[test]
fn a_mask_is_refined_only_on_its_own_frame() {
    let street = Street::seeing(&sight());
    let told = street.picks(street.pointing(&[point(0.0, 0.0)]));
    let mut extra = point(96.0, 0.0);
    extra["side"] = json!("extra");
    let mut input = street.pointing(&[extra]);
    input["mask"] = told["mask"].clone();
    let refined = street.picks(input.clone());
    assert_eq!(refined["mask"], told["mask"]);
    let [(mask, object)] = &street.picked()[..] else {
        panic!("маска та же");
    };
    assert_eq!((object.clues.len(), object.reading), (2, Some(2)));
    assert_eq!(object.clues[1].side, ClueSide::Extra);

    let mut elsewhere = input.clone();
    elsewhere["at"] = json!("3s");
    let refusal = street.refuses(elsewhere);
    assert_eq!(reason(&refusal), reasons::MASKS_OTHER_FRAME);
    assert_eq!(refusal.details["shown_at"], "1s");
    for (field, value) in [
        ("owner", json!("clip")),
        (
            "around",
            json!({ "from": { "x": 0.0, "y": 0.0 }, "to": { "x": 9.0, "y": 9.0 } }),
        ),
        ("points", json!([])),
    ] {
        let mut wrong = input.clone();
        wrong[field] = value;
        assert_eq!(street.refuses(wrong).field.as_deref(), Some(field));
    }

    let (mask, mut object) = (*mask, object.clone());
    object.fixes.push(ObjectFix {
        at: object.shown_at,
        shape: SeenCells::new(2, vec![255; 4]).unwrap(),
        strokes: vec![FixStroke {
            action: FixAction::Add,
            figure: FixFigure::Brush { reach: 0.05 },
            points: vec![[0.5, 0.5]],
        }],
    });
    street.edits_mask(MaskEdit::Object { mask, object });
    let refusal = street.refuses(input);
    assert_eq!(reason(&refusal), reasons::MASKS_FIXED_BY_HAND);
    street.bench.quiet(CUT_OUT);
}

/// Вырезать нечего, нечем или не у чего — отказ, и монтаж прежний.
#[test]
fn what_cannot_be_picked_is_refused_with_a_reason() {
    let sight = sight();
    let street = Street::seeing(&sight);
    let oval = MaskTemplate::centered(MaskShape::Ellipse, (300.0, 200.0));
    street.edits_mask(MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: oval,
    });
    let document = street.bench.document();
    let mask = document.clip(street.clip).unwrap().masks().masks()[0].id();
    let middle = || street.pointing(&[point(0.0, 0.0)]);
    let with = |field: &str, value: Value| {
        let mut input = middle();
        input[field] = value;
        input
    };
    let mut extra = point(0.0, 0.0);
    extra["side"] = json!("extra");
    let many = vec![point(0.0, 0.0); 100];
    for (input, expected, field) in [
        (street.pointing(&[]), "value.out_of_range", "points"),
        (street.pointing(&[extra]), "value.out_of_range", "points"),
        (street.pointing(&many), "value.out_of_range", "points"),
        (
            street.pointing(&[point(-5_000.0, 0.0)]),
            "masks.nothing_here",
            "points",
        ),
        (with("at", json!("20s")), "value.out_of_range", "at"),
        (
            with("mask", json!(format!("mask:{}", mask.value()))),
            "mask.shape_wrong",
            "mask",
        ),
        (with("mask", json!("mask:900")), "mask.not_found", "mask"),
        (
            with("owner", json!({ "effect": "effect:900" })),
            "effect.not_found",
            "owner",
        ),
        (with("clip", json!("clip:900")), "clip.not_found", "clip"),
    ] {
        let refusal = street.refuses(input.clone());
        assert_eq!(reason(&refusal), expected, "{input}");
        assert_eq!(refusal.field.as_deref(), Some(field), "{input}");
    }
    assert_eq!(sight.looks(), 0, "на кадр смотреть было незачем");
    sight.things.will_find(&[], 0);
    assert_eq!(reason(&street.refuses(middle())), "masks.nothing_here");
    street.loses_networks();
    let refusal = street.refuses(middle());
    assert_eq!(reason(&refusal), reasons::MASKS_MODEL_ABSENT);
    assert!(refusal.details["fetch"]["models"].is_array());
    assert_eq!(street.bench.document(), document);
}

/// Пока смотрели, маску поправили рукой или клип убрали: найденное относилось к прежнему. Остановили — кадр отпускают.
#[test]
fn what_changed_meanwhile_is_not_overwritten() {
    for deed in ["refined", "deleted", "stopped"] {
        let sight = sight();
        let street = Street::seeing(&sight);
        let told = street.picks(street.pointing(&[point(0.0, 0.0)]));
        let mut input = street.pointing(&[point(96.0, 0.0)]);
        input["mask"] = told["mask"].clone();
        sight.things.state().is_slow = true;
        let owner = street.bench.owner;
        let job = street.bench.orders(owner, PICK, input);
        street.bench.wait(job, "взгляда", |_| sight.looks() == 2);
        let (mask, mut object) = street.picked().remove(0);
        let expected = match deed {
            "refined" => {
                object.clues[0].at = [0.4, 0.4];
                street.edits_mask(MaskEdit::Object { mask, object });
                JobState::Outdated
            }
            "deleted" => {
                street.deletes(street.clip);
                JobState::Outdated
            }
            _ => {
                let session = street.bench.host.session();
                session.cancel_job(owner, job).unwrap();
                JobState::Cancelled
            }
        };
        let before = street.bench.document();
        assert_eq!(street.bench.ended(job), expected, "{deed}");
        street.bench.quiet(PICK);
        assert_eq!(street.bench.document(), before, "{deed}");
        street.bench.quiet(CUT_OUT);
    }
}

/// Пока смотрели на кадр, человек закрасил другой кадр той же маски, а то и выбрал другой край. Точка ложится, а закрашенное и край остаются его: ответ меняет только то, о чём спрашивали.
#[test]
fn what_a_hand_painted_meanwhile_stays_under_a_new_point() {
    for edge in [ObjectEdge::default(), ObjectEdge::Hair] {
        let sight = sight();
        let street = Street::seeing(&sight);
        let told = street.picks(street.pointing(&[point(0.0, 0.0)]));
        let painted = |cells: [u8; 4]| ObjectFix {
            at: Time::from_ticks(TICKS_PER_SECOND * 2),
            shape: SeenCells::new(2, cells.to_vec()).unwrap(),
            strokes: vec![FixStroke {
                action: FixAction::Add,
                figure: FixFigure::Brush { reach: 0.05 },
                points: vec![[0.5, 0.5]],
            }],
        };
        let (mask, mut object) = street.picked().remove(0);
        object.fixes = vec![painted([255, 255, 255, 255])];
        street.edits_mask(MaskEdit::Object {
            mask,
            object: object.clone(),
        });
        let mut input = street.pointing(&[point(96.0, 0.0)]);
        input["mask"] = told["mask"].clone();
        sight.things.state().is_slow = true;
        let job = street.bench.orders(street.bench.owner, PICK, input);
        street.bench.wait(job, "взгляда", |_| sight.looks() == 2);
        // Клеток столько же, а закрашены другие.
        let now = painted([0, 255, 0, 255]);
        object.fixes = vec![now.clone()];
        object.edge = edge;
        street.edits_mask(MaskEdit::Object { mask, object });
        sight.things.state().is_slow = false;
        let told = super::objects::told(street.bench.ended(job));
        assert_eq!(told["mask"], named_mask(mask));
        let (_, object) = street.picked().remove(0);
        assert_eq!(object.fixes, [now], "закрашенное рукой пропало");
        assert_eq!(object.edge, edge);
        assert_eq!(object.clues.len(), 2, "новая точка на месте");
        street.bench.quiet(CUT_OUT);
    }
}

fn named_mask(mask: MaskId) -> Value {
    json!(format!("mask:{}", mask.value()))
}
