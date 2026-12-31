//! Тесты истории правок и жестов: Undo/Redo, контрольная точка сохранения и граница памяти.
//! Тесты проверяют наблюдаемое состояние документа, а не внутреннее устройство истории.

// Импортируем общие помощники тестов контроллера: документ, команды, время и интервалы.
use super::*;
// Импортируем границу памяти истории: проверка сравнивает с ней число отмен.
use crate::editor::history::HISTORY_CAPACITY;
use crate::model::project::{GapPolicy, LinkPolicy, Material, NewRow, NewTrackPlace, TrackKind};
// Импортируем системное время: успешная запись сообщает своё время.
use std::time::SystemTime;

// Сохраняем документ так, как это делает настоящая запись файла:
// начинаем запись, получаем метку и подтверждаем успех в известное время.
fn simulate_successful_save(controller: &mut Viewer) {
    // Начинаем запись: контрольная точка делает снимок документа.
    let begin = controller
        .editor_mut()
        .begin_save(SaveTarget::OwnFile)
        .expect("запись начинается, если она не идёт");
    // Подтверждаем успех: время приходит от исполнителя записи.
    assert!(
        controller
            .editor_mut()
            .complete_save(begin.ticket, SystemTime::UNIX_EPOCH)
    );
}

// Keyframe command идёт тем же controller/history путём: Undo возвращает постоянное значение.
#[test]
fn keyframe_edit_is_undoable_without_changing_another_clip() {
    let mut test = test_document();
    let other_clip = test.audio_clip;
    let before_other = test
        .controller
        .document()
        .clip(other_clip)
        .expect("audio clip exists")
        .clone();
    apply_ok(
        &mut test.controller,
        EditorCommand::SetClipKeyframe {
            clip: test.video_clip,
            parameter: crate::model::keyframe::StyleParameter::Opacity.into(),
            at: seconds(1.0),
            value: 25.0.into(),
        },
    );
    assert_eq!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("video clip exists")
            .evaluated_style_at(seconds(1.0))
            .opacity,
        25.0
    );
    test.controller.undo().expect("keyframe edit is undoable");
    assert!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("video clip remains")
            .keyframes()
            .track(crate::model::keyframe::StyleParameter::Opacity)
            .is_none(),
        "undo must remove the key instead of leaving an orphaned track"
    );
    assert_eq!(
        test.controller.document().clip(other_clip),
        Some(&before_other),
        "keyframe action must never leak to another selected or neighbouring clip"
    );
}

// Готовим стиль клипа с заданной прозрачностью: остальные свойства остаются прежними.
fn style_with_opacity(controller: &Viewer, clip: ClipId, opacity: f32) -> ClipStyle {
    // Читаем текущий стиль клипа.
    let mut style = controller
        .document()
        .clip(clip)
        .expect("клип теста существует")
        .style()
        .clone();
    // Меняем одно свойство: команда несёт целый стиль.
    style.opacity = opacity;
    // Возвращаем готовое значение.
    style
}

// Применяем правку прозрачности клипа: значение читается из документа до команды.
fn apply_opacity(controller: &mut Viewer, clip: ClipId, opacity: f32) -> DocumentChange {
    // Готовим новое значение стиля отдельно от изменения документа.
    let style = style_with_opacity(controller, clip, opacity);
    // Применяем команду владельца документа.
    apply_ok(controller, EditorCommand::SetClipStyle { clip, style })
}

// Проверяем главный сценарий приёмки: разрез, отмена и повтор сохраняют идентификаторы и диапазоны.
#[test]
fn split_undo_redo_keeps_identifiers_and_ranges() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем состояние до разреза: с ним сравним возврат после отмены.
    let loaded = test.controller.document().clone();
    // Запоминаем клип до разреза: после отмены он обязан быть прежним.
    let clip_before = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("видеоклип теста существует")
        .clone();
    // Разрезаем видеоклип [0, 4) ровно по середине.
    let change = apply_ok(
        &mut test.controller,
        EditorCommand::SplitClips {
            clips: vec![test.video_clip],
            at: seconds(2.0),
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        },
    );
    // Забираем идентификатор правой части из описания изменения.
    let right = match change {
        // Разрез всегда описывает обе части.
        DocumentChange::ClipsSplit { rights } => rights[0],
        // Любое другое изменение означает ошибку теста.
        other => panic!("ожидался разрез, получено {other:?}"),
    };
    // Левая часть сохранила прежний идентификатор.
    assert!(test.controller.document().clip(test.video_clip).is_some());
    // Правая часть получила собственный идентификатор.
    assert_ne!(right, test.video_clip);
    // Запоминаем состояние после разреза: с ним сравним повтор.
    let split_state = test.controller.document().clone();
    // Отменяем разрез: жеста нет, поэтому история доступна.
    let undone = test.controller.undo().expect("отмена доступна без жеста");
    // Документ действительно вернулся в прежнее состояние.
    assert!(undone.is_restored());
    // Состояние до разреза вернулось в точности: идентификаторы, диапазоны и порядок клипов.
    assert_eq!(test.controller.document(), &loaded);
    // Правой части больше нет: её идентификатор исчез вместе с разрезом.
    assert!(test.controller.document().clip(right).is_none());
    // Клип вернулся целым: тот же диапазон на таймлайне.
    let restored = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("клип вернулся после отмены")
        .clone();
    // Диапазон на таймлайне совпадает с прежним.
    assert_eq!(restored.timeline(), clip_before.timeline());
    // Точка входа в источник тоже прежняя.
    assert_eq!(restored.source_start(), clip_before.source_start());
    // Повторяем отменённый разрез.
    let redone = test
        .controller
        .redo()
        .expect("повтор доступен после отмены");
    // Документ перешёл в состояние разреза.
    assert!(redone.is_restored());
    // Состояние после повтора совпадает с состоянием после разреза в точности.
    assert_eq!(test.controller.document(), &split_state);
    // Правая часть вернулась с тем же идентификатором, а не с новым.
    assert!(test.controller.document().clip(right).is_some());
    // Диапазоны двух частей разреза: [0, 2) и [2, 4).
    assert_eq!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("левая часть существует")
            .timeline(),
        range(0.0, 2.0)
    );
    // Правая часть занимает вторую половину.
    assert_eq!(
        test.controller
            .document()
            .clip(right)
            .expect("правая часть существует")
            .timeline(),
        range(2.0, 4.0)
    );
    // Разрез остаётся одной записью истории: отменяется целиком.
    assert!(test.controller.can_undo());
}

// Проверяем приёмку жеста: сотня промежуточных обновлений даёт одну запись истории.
#[test]
fn long_gesture_leaves_one_history_entry() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем стиль до жеста: после одной отмены он обязан вернуться таким же.
    let style_before = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("видеоклип теста существует")
        .style()
        .clone();
    // Открываем жест так же, как это делает перетаскивание слайдера.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Прогоняем сто промежуточных обновлений, как при долгом перетаскивании.
    for step in 0..100 {
        // Каждый кадр жеста меняет документ живым предпросмотром.
        apply_opacity(&mut test.controller, test.video_clip, step as f32);
    }
    // Документ показывает последнее значение: предпросмотр живой, а не отложенный до отпускания.
    assert_eq!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("видеоклип теста существует")
            .style()
            .opacity,
        99.0
    );
    // Пока жест открыт, отменять нечего: записи истории ещё нет.
    assert!(!test.controller.can_undo());
    // Подтверждаем жест так же, как это делает отпускание мыши.
    let outcome = test.controller.commit_gesture();
    // Весь жест стал одной записью, а не сотней.
    assert!(matches!(outcome, GestureOutcome::Committed(_)));
    // Запись появилась: отмена снова доступна.
    assert!(test.controller.can_undo());
    // Одна отмена возвращает стиль к состоянию до жеста.
    test.controller.undo().expect("отмена доступна без жеста");
    // Стиль совпадает с прежним целиком, а не только по прозрачности.
    assert_eq!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("видеоклип теста существует")
            .style(),
        &style_before
    );
    // Больше отменять нечего: запись была ровно одна.
    assert!(!test.controller.can_undo());
}

// Проверяем, что нажатие без движения не создаёт записи истории.
#[test]
fn gesture_without_changes_leaves_no_entry() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ и ревизию до жеста.
    let document_before = test.controller.document().clone();
    let revision_before = test.controller.revision();
    // Открываем жест и сразу подтверждаем его: движения не было.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Подтверждение пустого жеста честно сообщает, что менять было нечего.
    assert_eq!(
        test.controller.commit_gesture(),
        GestureOutcome::NothingChanged
    );
    // Документ остался прежним.
    assert_eq!(test.controller.document(), &document_before);
    // Ревизия не выросла: превью не нужно пересчитывать кадр.
    assert_eq!(test.controller.revision(), revision_before);
    // Истории жест не коснулся.
    assert!(!test.controller.can_undo());
}

// Проверяем отмену жеста: документ возвращается к состоянию до его начала, а история не меняется.
#[test]
fn cancelled_gesture_returns_document_and_keeps_history() {
    // Собираем документ теста.
    let mut test = test_document();
    // Делаем одну настоящую правку до жеста: она должна пережить отмену жеста.
    apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(1.0) },
    );
    // Запоминаем состояние перед жестом: к нему вернёт отмена.
    let before_gesture = test.controller.document().clone();
    // Открываем жест и меняем свойства клипа живым предпросмотром.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Правка внутри жеста видна документу сразу.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Документ отличается от состояния до жеста: предпросмотр действительно живой.
    assert_ne!(test.controller.document(), &before_gesture);
    // Отмена возвращает состояние до начала жеста.
    assert_eq!(test.controller.cancel_gesture(), GestureOutcome::Cancelled);
    // Документ вернулся ровно к состоянию перед жестом, а не к пустому проекту.
    assert_eq!(test.controller.document(), &before_gesture);
    // Отменять по-прежнему можно только маркер: жест не оставил записи.
    assert!(test.controller.can_undo());
    // Отменяем маркер: история осталась прежней и доступной.
    test.controller.undo().expect("отмена доступна без жеста");
    // Маркер исчез: отменялась именно прежняя правка.
    assert!(test.controller.document().markers().is_empty());
    // Больше отменять нечего.
    assert!(!test.controller.can_undo());
}

// Проверяем, что отмена группового действия внутри жеста атомарна.
#[test]
fn cancelled_group_gesture_changes_nothing() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ до жеста: после отмены он обязан совпасть с этим снимком.
    let document_before = test.controller.document().clone();
    // Открываем жест.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Готовим новое значение стиля до групповой команды: документ читается отдельно от правки.
    let style = style_with_opacity(&test.controller, test.video_clip, 50.0);
    // Применяем группу: свойства, скорость и маркер одной командой.
    apply_ok(
        &mut test.controller,
        EditorCommand::Group(vec![
            // Правка свойств клипа.
            EditorCommand::SetClipStyle {
                clip: test.video_clip,
                style,
            },
            // Правка скорости того же клипа.
            EditorCommand::SetClipSpeeds {
                paces: vec![crate::model::project::ClipPace {
                    clip: test.video_clip,
                    speed: Speed::from_multiplier(2.0)
                        .expect("скорость 2x допустима")
                        .into(),
                }],
                gap: GapPolicy::Keep,
                links: crate::model::project::LinkPolicy::PreserveLinks,
            },
            // Новый маркер на линейке.
            EditorCommand::AddMarker { at: seconds(3.0) },
        ]),
    );
    // Отмена жеста возвращает документ целиком.
    assert_eq!(test.controller.cancel_gesture(), GestureOutcome::Cancelled);
    // Ни одно из изменений группы не осталось: сравнение идёт по всему документу.
    assert_eq!(test.controller.document(), &document_before);
    // Записи истории не появилось: отменять нечего.
    assert!(!test.controller.can_undo());
}

// Проверяем, что пакетная операция отменяется одной записью истории.
#[test]
fn group_command_is_one_history_entry() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ до группы: отмена обязана вернуть его целиком.
    let document_before = test.controller.document().clone();
    // Готовим новое значение стиля до групповой команды.
    let style = style_with_opacity(&test.controller, test.video_clip, 50.0);
    // Отправляем группу из трёх правок без жеста: она идёт одной командой.
    apply_ok(
        &mut test.controller,
        EditorCommand::Group(vec![
            // Правка свойств клипа.
            EditorCommand::SetClipStyle {
                clip: test.video_clip,
                style,
            },
            // Правка скорости того же клипа.
            EditorCommand::SetClipSpeeds {
                paces: vec![crate::model::project::ClipPace {
                    clip: test.video_clip,
                    speed: Speed::from_multiplier(2.0)
                        .expect("скорость 2x допустима")
                        .into(),
                }],
                gap: GapPolicy::Keep,
                links: crate::model::project::LinkPolicy::PreserveLinks,
            },
            // Новый маркер на линейке.
            EditorCommand::AddMarker { at: seconds(3.0) },
        ]),
    );
    // Все три части дошли до документа.
    assert_eq!(
        test.controller
            .document()
            .clip(test.video_clip)
            .expect("видеоклип теста существует")
            .style()
            .opacity,
        50.0
    );
    // Маркер тоже на месте.
    assert_eq!(test.controller.document().markers().len(), 1);
    // Отменяем пакетную операцию.
    test.controller.undo().expect("отмена доступна без жеста");
    // Документ вернулся к состоянию до группы целиком.
    assert_eq!(test.controller.document(), &document_before);
    // Второй отмены нет: группа была одной записью истории.
    assert!(!test.controller.can_undo());
}

// Проверяем, что повтор уже действующего значения не создаёт записи истории.
#[test]
fn repeated_value_leaves_no_entry() {
    // Собираем документ теста.
    let mut test = test_document();
    // Первая правка прозрачности создаёт запись истории.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Запоминаем документ после первой правки.
    let after_first_edit = test.controller.document().clone();
    // Повторяем то же самое значение: для документа это no-op.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Документ не изменился.
    assert_eq!(test.controller.document(), &after_first_edit);
    // Отменяем единственную правку.
    test.controller.undo().expect("отмена доступна без жеста");
    // Повтор значения не оставил второй записи: отменять больше нечего.
    assert!(!test.controller.can_undo());
}

// Проверяем ветвление истории: новое изменение после отмены стирает повтор.
#[test]
fn change_after_undo_clears_redo() {
    // Собираем документ теста.
    let mut test = test_document();
    // Две разные правки: свойства клипа и маркер линейки.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Вторая правка идёт в отдельную запись.
    apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(1.0) },
    );
    // Отменять есть что, повторять пока нечего.
    assert!(test.controller.can_undo());
    assert!(!test.controller.can_redo());
    // Отменяем последнюю правку.
    test.controller.undo().expect("отмена доступна без жеста");
    // Повтор отменённого снова доступен.
    assert!(test.controller.can_redo());
    // Новая правка после отмены стирает повторяемую ветку.
    apply_ok(
        &mut test.controller,
        EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip: test.video_clip,
                speed: Speed::from_multiplier(2.0)
                    .expect("скорость 2x допустима")
                    .into(),
            }],
            gap: GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
        },
    );
    // Повторять больше нечего: ветка истории стала линейной.
    assert!(!test.controller.can_redo());
}

// Проверяем признак несохранённых правок: он следует за содержимым, а не за счётчиком ревизий.
#[test]
fn dirty_follows_savepoint_not_revision_counter() {
    // Собираем документ теста.
    let mut test = test_document();
    // Свежий проект: правок нет, файла тоже.
    assert_eq!(test.controller.save_state(), SaveState::NeverSaved);
    // Успешная запись файла делает документ сохранённым: это делает исполнитель записи.
    simulate_successful_save(&mut test.controller);
    // Документ совпадает с содержимым файла.
    assert_eq!(test.controller.save_state(), SaveState::Saved);
    // Правка делает документ грязным.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Появились несохранённые изменения.
    assert_eq!(test.controller.save_state(), SaveState::Dirty);
    // Отмена возвращает документ к сохранённому состоянию: он снова чистый,
    // хотя ревизия за это время успела вырасти.
    test.controller.undo().expect("отмена доступна без жеста");
    // Признак чистоты считается сравнением содержимого, а ревизия уже не начальная.
    assert_eq!(test.controller.save_state(), SaveState::Saved);
    // Ревизия выросла на правку и на отмену: счётчик ревизий не равен признаку чистоты.
    assert!(test.controller.revision().value() > 0);
    // Повтор правки снова делает документ грязным.
    test.controller
        .redo()
        .expect("повтор доступен после отмены");
    // Ветка истории вернула несохранённое состояние.
    assert_eq!(test.controller.save_state(), SaveState::Dirty);
}

// Проверяем ветвление после отмены: новая правка снова делает документ грязным.
#[test]
fn new_change_after_undo_is_dirty_again() {
    // Собираем документ теста.
    let mut test = test_document();
    // Считаем исходное состояние сохранённым: файл записан без изменений.
    simulate_successful_save(&mut test.controller);
    // Две правки уводят документ от сохранённого состояния.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Вторая правка идёт отдельной записью.
    apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(1.0) },
    );
    // Документ отличается от сохранённого.
    assert_eq!(test.controller.save_state(), SaveState::Dirty);
    // Отменяем обе правки: документ снова совпадает с сохранённым.
    test.controller.undo().expect("первая отмена доступна");
    test.controller.undo().expect("вторая отмена доступна");
    // Документ вернулся к сохранённому состоянию.
    assert_eq!(test.controller.save_state(), SaveState::Saved);
    // Другая правка после отмены делает документ грязным.
    apply_ok(
        &mut test.controller,
        EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip: test.video_clip,
                speed: Speed::from_multiplier(2.0)
                    .expect("скорость 2x допустима")
                    .into(),
            }],
            gap: GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
        },
    );
    // Появились несохранённые изменения.
    assert_eq!(test.controller.save_state(), SaveState::Dirty);
    // Ветка повтора стёрта: история снова линейная.
    assert!(!test.controller.can_redo());
}

// Проверяем границу памяти: старые состояния забываются, свежие остаются.
#[test]
fn history_forgets_oldest_states() {
    // Собираем документ теста.
    let mut test = test_document();
    // Делаем больше правок, чем история способна запомнить.
    let edits = HISTORY_CAPACITY + 5;
    // Каждая правка меняет одно свойство стиля: документ остаётся маленьким.
    for step in 0..edits {
        // Правка идёт отдельной записью, потому что жеста нет.
        apply_opacity(&mut test.controller, test.video_clip, step as f32);
    }
    // Считаем, сколько раз документ можно вернуть назад.
    let mut steps = 0;
    // Отменяем, пока история это позволяет.
    while test.controller.can_undo() {
        // Каждая отмена возвращает документ на одно состояние назад.
        test.controller.undo().expect("отмена доступна без жеста");
        // Считаем шаги назад.
        steps += 1;
    }
    // История помнит ровно свою границу: самые старые состояния забыты.
    assert_eq!(steps, HISTORY_CAPACITY - 1);
    // Дальше отменять нечего: отказ честный, а не холостое восстановление.
    assert_eq!(
        test.controller.undo().expect("отмена не падает"),
        HistoryOutcome::NothingToDo
    );
    // Отменённые состояния доступны для повтора.
    assert!(test.controller.can_redo());
}

// Проверяем, что во время открытого жеста история недоступна.
#[test]
fn undo_is_refused_while_gesture_is_open() {
    // Собираем документ теста.
    let mut test = test_document();
    // Правка до жеста: отменять есть что.
    apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(1.0) },
    );
    // Открываем жест и меняем свойства клипа.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Правка внутри жеста остаётся живым предпросмотром.
    apply_opacity(&mut test.controller, test.video_clip, 50.0);
    // Отмена и повтор отклоняются с точной причиной: история ждёт подтверждения жеста.
    assert_eq!(
        test.controller
            .undo()
            .expect_err("отмена во время жеста отклоняется"),
        HistoryError::GestureOpen
    );
    // Повтор отклоняется по той же причине.
    assert_eq!(
        test.controller
            .redo()
            .expect_err("повтор во время жеста отклоняется"),
        HistoryError::GestureOpen
    );
    // Признаки доступности гасят кнопки истории, пока жест открыт.
    assert!(!test.controller.can_undo());
    assert!(!test.controller.can_redo());
    // После подтверждения жеста история снова доступна.
    test.controller.commit_gesture();
    // Отменять можно и маркер, и подтверждённый жест.
    assert!(test.controller.can_undo());
}

// Проверяем отказы управления жестом: вложенный жест и запоздалые сигналы панели.
#[test]
fn second_gesture_is_refused_and_late_signals_are_harmless() {
    // Собираем документ теста.
    let mut test = test_document();
    // Открываем жест.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Вложенный жест запрещён: два жеста перепутали бы записи истории.
    assert_eq!(
        test.controller
            .begin_gesture()
            .expect_err("второй жест отклоняется"),
        GestureError::AlreadyOpen
    );
    // Подтверждение закрывает жест.
    test.controller.commit_gesture();
    // Запоздалый сигнал подтверждения ничего не меняет и не создаёт записи.
    assert_eq!(
        test.controller.commit_gesture(),
        GestureOutcome::AlreadyClosed
    );
    // Запоздалая отмена ведёт себя так же.
    assert_eq!(
        test.controller.cancel_gesture(),
        GestureOutcome::AlreadyClosed
    );
    // Истории запоздалые сигналы не коснулись.
    assert!(!test.controller.can_undo());
}

// Проверяем поведение при удалении объекта во время жеста: правка входит в жест.
#[test]
fn deletion_inside_gesture_is_undone_with_it() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ до жеста.
    let document_before = test.controller.document().clone();
    // Открываем жест.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Внутри жеста удаляют клип: правило одно — команда становится частью жеста.
    apply_ok(
        &mut test.controller,
        EditorCommand::DeleteClips {
            clips: vec![test.video_clip],
            gap: GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        },
    );
    // Клип действительно исчез из документа.
    assert!(test.controller.document().clip(test.video_clip).is_none());
    // Отмена жеста возвращает и правку, и удаление: жест остаётся целым.
    assert_eq!(test.controller.cancel_gesture(), GestureOutcome::Cancelled);
    // Документ совпадает с состоянием до жеста.
    assert_eq!(test.controller.document(), &document_before);
    // Записи истории не появилось.
    assert!(!test.controller.can_undo());
}

// Проверяем, что обновление жеста по исчезнувшему объекту получает понятную причину отказа.
#[test]
fn gesture_update_after_object_deletion_reports_reason() {
    // Собираем документ теста.
    let mut test = test_document();
    // Открываем жест и удаляем клип, к которому относились обновления.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Удаление входит в жест.
    apply_ok(
        &mut test.controller,
        EditorCommand::DeleteClips {
            clips: vec![test.video_clip],
            gap: GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        },
    );
    // Следующее обновление жеста получает доменную причину, а не тихий no-op.
    // Стиль собираем с нуля: клипа, у которого его можно прочитать, больше нет.
    let style = ClipStyle {
        // Значение свойства роли не играет: команда отклоняется по отсутствию клипа.
        opacity: 50.0,
        // Остальные свойства берём по умолчанию.
        ..ClipStyle::default()
    };
    // Проверяем причину отказа обновления.
    assert_eq!(
        test.controller.apply(EditorCommand::SetClipStyle {
            clip: test.video_clip,
            style,
        }),
        Err(CommandError::Clip(ClipOpError::ClipNotFound))
    );
    // Отмена жеста возможна: объект вернётся вместе с жестом.
    assert_eq!(test.controller.cancel_gesture(), GestureOutcome::Cancelled);
}

// Проверяем смену проекта во время жеста: жест прекращается, история начинается заново.
#[test]
fn replacing_document_stops_gesture_and_clears_history() {
    // Собираем документ теста.
    let mut test = test_document();
    // Правка до смены проекта: она принадлежит прежнему документу.
    apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(1.0) },
    );
    // Открываем жест на прежнем документе.
    test.controller
        .begin_gesture()
        .expect("первый жест открывается");
    // Запоминаем ревизию до смены проекта.
    let revision_before = test.controller.revision();
    // Открываем другой проект: пустой документ с настройками по умолчанию.
    let fresh = Project::new(ProjectSettings::default());
    // Смена проекта возвращает ревизию нового документа: у нового проекта файла нет.
    let revision_after = test
        .controller
        .replace_document(fresh.clone(), DocumentOrigin::New);
    // Ревизия растёт вперёд: превью не примет снимок прежнего проекта за новый.
    assert!(revision_after > revision_before);
    // Документ заменился целиком.
    assert_eq!(test.controller.document(), &fresh);
    // Жест прежнего проекта прекращён: он к новому документу не относится.
    assert!(!test.controller.gesture_active());
    // История и контрольная точка начались заново.
    assert!(!test.controller.can_undo());
    assert!(!test.controller.can_redo());
    // Новый проект ещё не сохраняли и не меняли.
    assert_eq!(test.controller.save_state(), SaveState::NeverSaved);
}

/// Подстройка проекта под первое видео и сам клип — одна правка для отмены.
#[test]
fn undo_returns_the_project_format_together_with_the_first_clip() {
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{LinkPolicy, SourceEdit};
    use crate::model::settings::{FrameRate, FrameSize};

    let mut controller = Viewer::new(Project::new(ProjectSettings::default()));
    let vertical = MediaSourceSpec::new(
        "phone.mp4",
        MediaStreams::only(MediaKind::Video),
        Time::try_from_secs_f64(3.0).unwrap(),
    )
    .with_video_frame_size(FrameSize::new(1080, 1920).unwrap())
    .with_frame_rate(FrameRate::whole(60).unwrap());
    controller
        .apply(EditorCommand::AddMediaSource { spec: vertical })
        .unwrap();
    let media = controller.document().media_sources()[0].id();
    controller
        .apply(EditorCommand::PlaceSource {
            material: Material::Media(media),
            edit: SourceEdit::Append,
            at: Time::ZERO,
            links: LinkPolicy::PreserveLinks,
        })
        .unwrap();
    let label = |controller: &Viewer| controller.document().settings().label();
    assert_eq!(label(&controller), "1080×1920 60fps");
    controller.undo().unwrap();
    assert_eq!(label(&controller), "1920×1080 30fps");
    assert_eq!(controller.document().clip_count(), 0);
}

/// Кадр предпросмотра — документ до жеста плюс одна команда, а не правка поверх прошлого кадра.
#[test]
fn preview_replaces_the_previous_frame() {
    let document = test_document();
    let mut controller = document.controller;
    let clip = document.video_clip;
    let start = |controller: &Viewer| controller.document().clip(clip).unwrap().start();
    let before = controller.document().clone();
    let trim = |at: f64| EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::Start,
        at: seconds(at),
    };
    let marker = || EditorCommand::AddMarker { at: seconds(1.0) };

    controller.begin_gesture().unwrap();
    controller.preview(trim(1.0)).unwrap();
    assert_eq!(start(&controller), seconds(1.0));
    assert!(*controller.document_before_preview() == before);

    // Отвергнутый кадр оставляет на экране прошлый.
    let shown = controller.document().clone();
    let revision = controller.revision();
    assert!(controller.preview(trim(1000.0)).is_err());
    assert!(*controller.document() == shown);
    assert_eq!(controller.revision(), revision);

    // Посторонняя правка посреди жеста переживает следующий кадр и возврат на место.
    controller.apply(marker()).unwrap();
    controller.preview(trim(0.5)).unwrap();
    assert_eq!(start(&controller), seconds(0.5));
    assert_eq!(
        controller.document().markers().len(),
        before.markers().len() + 1
    );
    let home = before.clip(clip).unwrap().start();
    controller.preview(trim(home.as_secs_f64())).unwrap();
    assert_eq!(start(&controller), home);
    controller.commit_gesture();
    assert_eq!(
        controller.document().markers().len(),
        before.markers().len() + 1
    );

    controller.undo().unwrap();
    assert!(*controller.document() == before);
    assert!(!controller.can_undo(), "весь жест — одна запись");

    // Вне жеста предпросмотр — обычная правка со своей записью истории.
    controller.preview(trim(1.0)).unwrap();
    assert!(controller.can_undo());
}

/// Две правки одного жеста, одна из них предпросмотром: ни одна не стирает другую.
#[test]
fn a_command_lands_under_the_preview() {
    let document = test_document();
    let mut controller = document.controller;
    let clip = document.video_clip;
    controller.begin_gesture().unwrap();
    let speed = Speed::from_multiplier(2.0).unwrap();
    let faster = EditorCommand::SetClipSpeeds {
        paces: vec![crate::model::project::ClipPace {
            clip,
            speed: speed.into(),
        }],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    controller.preview(faster).unwrap();
    apply_opacity(&mut controller, clip, 40.0);
    let edited = controller.document().clip(clip).unwrap();
    assert_eq!(edited.speed().constant(), Some(speed));
    assert_eq!(edited.style().opacity, 40.0);

    // Клип удалили посреди жеста: показывать нечего, но удаление остаётся.
    controller
        .apply(EditorCommand::DeleteClips {
            clips: vec![clip],
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        })
        .unwrap();
    assert!(controller.document().clip(clip).is_none());
    controller.preview_nothing();
    assert!(controller.document().clip(clip).is_none());
    controller.commit_gesture();
    controller.undo().unwrap();
    assert!(
        controller
            .document()
            .clip(clip)
            .unwrap()
            .speed()
            .is_normal()
    );
}

/// Главную дорожку держат и пустой: на ней стоит монтаж. Ниже легла другая — и эта стала обычной, а пустые обычные уходят.
#[test]
fn a_former_main_track_goes_when_another_takes_its_place() {
    let test = test_document();
    let mut editor = test.controller;
    let main = editor.document().main_track().unwrap();
    let to_new_track = |clip, place| {
        EditorCommand::MoveToNewTrack(NewRow {
            kind: TrackKind::Video,
            place,
            clips: vec![(clip, Time::ZERO)],
        })
    };
    let clips = editor.document().track(main).unwrap().clips().iter();
    let clips: Vec<_> = clips.map(crate::model::project::Clip::id).collect();
    for clip in &clips {
        apply_ok(&mut editor, to_new_track(*clip, NewTrackPlace::Above(main)));
    }
    // Клипов на главной больше нет, но монтаж стоит на ней.
    assert_eq!(editor.document().main_track(), Some(main));
    assert!(editor.document().track(main).unwrap().clips().is_empty());
    let with_empty_main = editor.confirmed_document().clone();
    apply_ok(&mut editor, to_new_track(clips[0], NewTrackPlace::Bottom));
    let done = editor.confirmed_document().clone();
    assert!(done.track(main).is_none(), "пустая и больше не главная");
    assert_eq!(super::dice::reopened(&done).as_ref(), Ok(&done));
    editor.undo().unwrap();
    assert_eq!(*editor.confirmed_document(), with_empty_main);
}

/// Пустая дорожка, которую настроили, переживает и удаление последнего клипа, и файл. Сняли последнюю настройку — она уходит:
/// правка убирает ту, которую сама сделала лишней.
#[test]
fn an_empty_track_lives_while_it_is_tuned() {
    let test = test_document();
    let mut editor = test.controller;
    let track = test.text_track;
    let state = |state| EditorCommand::SetTrackState { track, state };
    let hidden = TrackState::Visibility(false);
    apply_ok(&mut editor, state(hidden));
    let document = editor.document().clone();
    let clips = document.track(track).unwrap().clips().iter();
    let delete = EditorCommand::DeleteClips {
        clips: clips.map(crate::model::project::Clip::id).collect(),
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    apply_ok(&mut editor, delete);
    let kept = editor.confirmed_document().clone();
    assert!(kept.track(track).unwrap().clips().is_empty());
    assert_eq!(super::dice::reopened(&kept).as_ref(), Ok(&kept));
    apply_ok(&mut editor, state(TrackState::Visibility(true)));
    assert!(editor.document().track(track).is_none());
    editor.undo().unwrap();
    assert_eq!(*editor.confirmed_document(), kept);
}

/// Версия в итоге команды есть всегда, а своя запись истории — нет. Команда, которая ничего не изменила, и шаг жеста называют чужую, и продолжать по ней нечего.
#[test]
fn an_outcome_says_whether_the_history_has_its_entry() {
    let mut test = test_document();
    let track = test.controller.document().tracks()[0].id();
    let volume = |level: f64| EditorCommand::SetTrackState {
        track,
        state: TrackState::Volume(crate::model::sound_mix::Volume::from_db(level)),
    };
    let mut apply = |command| test.controller.apply(command).unwrap();
    let first = apply(volume(-3.0));
    assert!(first.is_recorded());
    let same = apply(volume(-3.0));
    assert!(!same.is_recorded());
    assert_eq!(same.revision(), first.revision());
    test.controller.begin_gesture().unwrap();
    let step = test.controller.apply(volume(-6.0)).unwrap();
    assert!(!step.is_unchanged() && !step.is_recorded());
}
