//! Тесты контроллера: единственная точка изменений, блокировки, атомарность групп и ревизия.
//! Тесты проверяют поведение команд документа, а не внутреннее устройство контроллера.

use super::*;
use crate::test_support::Viewer;
// Импортируем стиль клипа: правка свойств идёт готовым значением.
use crate::model::clip_style::ClipStyle;
use crate::model::lut::LutSettings;
use crate::model::text::TextEdit;
use color::LutInput;
// Импортируем устойчивые идентификаторы документа.
use crate::model::ids::{ClipId, MarkerId, MediaId, TrackId};
// Импортируем вид материала: от него зависит, на какую дорожку встанет клип.
use crate::model::media::MediaKind;
// Импортируем типы документа, которыми собирается тестовый проект.
use crate::model::project::{
    ClipContent, ClipEdge, ClipOpError, ClipSpec, Project, Speed, TrackKind, TrackState,
};
// Импортируем настройки проекта для проверки команды настроек.
use crate::model::settings::{FrameRate, FrameSize, ProjectSettings, SettingsEdit};
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Подмодуль тестов истории правок и жестов: шаг 04.
mod accepting;
mod batch_memory;
mod by_parts;
pub(crate) mod choosing;
mod circles;
mod compounds;
mod counting;
pub(crate) mod dice;
mod formats;
mod heavy;
mod history;
mod labels;
mod leans;
mod long_chains;
mod look_numbers;
mod looks;
pub(crate) mod merging;
mod modulators;
mod music;
mod numbers;
mod pairs;
mod places;
mod property_edits;
mod renewed_file;
mod reverting;
mod rules;
mod several_hands;
mod sharing;
mod standing;
mod starts;
mod touched;
mod touched_inside;
mod yielding;

// Переводим секунды теста в точное время документа.
fn seconds(value: f64) -> Time {
    // Нечисловых значений в тестах нет, поэтому ошибка означает ошибку теста.
    Time::try_from_secs_f64(value).expect("секунды теста должны быть числом")
}

// Собираем полуоткрытый интервал теста из секунд.
fn range(start: f64, end: f64) -> TimeRange {
    // Интервалы тестов корректны по построению.
    TimeRange::new(seconds(start), seconds(end)).expect("интервал теста должен быть корректным")
}

// Документ теста: три дорожки со своими клипами и контроллер над ними.
struct TestDocument {
    // Владелец документа, которым проверяются команды.
    controller: Viewer,
    // Видеодорожка с клипом.
    video_track: TrackId,
    // Аудиодорожка с клипом.
    audio_track: TrackId,
    // Текстовая дорожка с текстовым клипом.
    text_track: TrackId,
    // Видеоклип [0, 4) при обычной скорости.
    video_clip: ClipId,
    // Исходный video source: relink проверяет источник, который уже используют клипы.
    video_source: MediaId,
    // Аудиоклип [0, 4) при обычной скорости.
    audio_clip: ClipId,
}

// Собираем документ теста теми же методами, что и настоящий проект.
fn test_document() -> TestDocument {
    // Открываем пустой документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Добавляем материалы: видео и звук по двадцать секунд.
    let video_source = project
        .add_media_source("clip.mp4", MediaKind::Video, seconds(20.0))
        .expect("видеоисточник теста должен добавиться");
    // Звуковой материал такой же длительности.
    let audio_source = project
        .add_media_source("music.wav", MediaKind::Audio, seconds(20.0))
        .expect("звуковой источник теста должен добавиться");
    // Добавляем дорожки всех трёх видов.
    let video_track = project.add_track(TrackKind::Video, "V1");
    // Аудиодорожка для звука.
    let audio_track = project.add_track(TrackKind::Audio, "A1");
    // Текстовая дорожка для подписи.
    let text_track = project.add_track(TrackKind::Text, "T1");
    // Ставим видеоклип со второй секунды материала.
    let video_clip = project
        .add_clip(
            video_track,
            ClipSpec::media(
                "clip.mp4",
                video_source,
                range(0.0, 4.0),
                seconds(2.0),
                Speed::NORMAL,
            ),
        )
        .expect("видеоклип теста должен добавиться");
    // Ставим аудиоклип на звуковую дорожку.
    let audio_clip = project
        .add_clip(
            audio_track,
            ClipSpec::media(
                "music.wav",
                audio_source,
                range(0.0, 4.0),
                Time::ZERO,
                Speed::NORMAL,
            )
            .with_stream(MediaKind::Audio),
        )
        .expect("аудиоклип теста должен добавиться");
    // Ставим текстовый клип: источника у него нет.
    project
        .add_clip(
            text_track,
            ClipSpec::text("Title", "Title", range(0.0, 2.0)),
        )
        .expect("текстовый клип теста должен добавиться");
    // Возвращаем контроллер и идентификаторы объектов, которыми адресуются команды.
    TestDocument {
        // Владелец документа над собранным проектом.
        controller: Viewer::new(project),
        // Видеодорожка теста.
        video_track,
        // Аудиодорожка теста.
        audio_track,
        // Текстовая дорожка теста.
        text_track,
        // Видеоклип теста.
        video_clip,
        // Source сохраняет этот ID после relink, поэтому existing clip не меняется.
        video_source,
        // Аудиоклип теста.
        audio_clip,
    }
}

// Применяем команду, которая обязана пройти, и возвращаем описание изменения.
fn apply_ok(controller: &mut Viewer, command: EditorCommand) -> DocumentChange {
    // Отказ означает ошибку теста: подготовка состояния обязана быть успешной.
    controller
        .apply(command)
        .expect("подготовительная команда теста должна пройти")
        .change()
        .clone()
}

// Готовим стиль клипа с изменённой прозрачностью.
fn edited_style(document: &Viewer, clip: ClipId) -> ClipStyle {
    // Читаем текущий стиль выбранного клипа.
    let mut style = document
        .document()
        .clip(clip)
        .expect("клип теста существует")
        .style()
        .clone();
    // Меняем одно свойство: остальные остаются прежними.
    style.opacity = 50.0;
    // Возвращаем новое значение стиля.
    style
}

// Проверяем, что заблокированная дорожка отклоняет правки свойств и скорости.
#[test]
fn locked_track_rejects_property_edits() {
    // Собираем документ теста.
    let mut test = test_document();
    // Блокируем видеодорожку тем же состоянием, что и кнопка замка в заголовке.
    apply_ok(
        &mut test.controller,
        EditorCommand::SetTrackState {
            track: test.video_track,
            state: TrackState::Lock(true),
        },
    );
    // Запоминаем документ и ревизию до отклонённых команд.
    let document_before = test.controller.document().clone();
    let revision_before = test.controller.revision();
    // Правка свойств клипа на заблокированной дорожке отклоняется с точной причиной.
    assert_eq!(
        test.controller.apply(EditorCommand::SetClipStyle {
            clip: test.video_clip,
            style: edited_style(&test.controller, test.video_clip),
        }),
        Err(CommandError::Clip(ClipOpError::TrackLocked))
    );
    // Правка скорости на той же дорожке отклоняется по той же причине.
    assert_eq!(
        test.controller.apply(EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip: test.video_clip,
                speed: Speed::from_multiplier(2.0)
                    .expect("скорость 2x допустима")
                    .into()
            }],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
        }),
        Err(CommandError::Clip(ClipOpError::TrackLocked))
    );
    // Эффект берёт номер раньше отказа: взятый номер тоже должен вернуться.
    assert_eq!(
        test.controller.apply(EditorCommand::AddClipEffect {
            clip: test.video_clip,
            kind: crate::model::creative::EffectKind::Lut(LutSettings::new(
                crate::test_support::lut_named("look"),
                LutInput::Screen,
            )),
            placement: crate::model::creative::EffectPlacement::Last,
        }),
        Err(CommandError::Clip(ClipOpError::TrackLocked))
    );
    // Документ остался прежним: отказ не оставил частичных изменений.
    assert_eq!(test.controller.document(), &document_before);
    // Ревизия не выросла: документ не менялся.
    assert_eq!(test.controller.revision(), revision_before);
}

// Текст проходит через ту же command/history границу, но не маскируется под изменение style.
#[test]
fn text_command_updates_content_and_undo_restores_it() {
    let mut test = test_document();
    let text_clip = test
        .controller
        .document()
        .tracks()
        .iter()
        .find(|track| track.id() == test.text_track)
        .expect("text track exists")
        .clips()[0]
        .id();

    let outcome = test
        .controller
        .apply(EditorCommand::EditClipText {
            clip: text_clip,
            edit: TextEdit::Write("Edited title".to_owned()),
        })
        .expect("text command must succeed");
    assert_eq!(
        outcome.change(),
        &DocumentChange::ClipTextChanged { clip: text_clip }
    );
    assert_eq!(
        test.controller
            .document()
            .clip(text_clip)
            .unwrap()
            .content(),
        &ClipContent::Text {
            text: "Edited title".to_owned()
        }
    );

    assert!(matches!(
        test.controller.undo().expect("text change can be undone"),
        HistoryOutcome::Restored(_)
    ));
    assert_eq!(
        test.controller
            .document()
            .clip(text_clip)
            .unwrap()
            .content(),
        &ClipContent::Text {
            text: "Title".to_owned()
        }
    );
}

// Проверяем, что отказ части группы не оставляет половину правок.
#[test]
fn failed_group_leaves_no_partial_changes() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ и ревизию до групповой команды.
    let document_before = test.controller.document().clone();
    let revision_before = test.controller.revision();
    // Собираем группу: удаление аудиоклипа и невозможная обрезка видеоклипа.
    let group = EditorCommand::Group(vec![
        // Первая часть сама по себе прошла бы: проверяем, что группа её не применила.
        EditorCommand::DeleteClips {
            clips: vec![test.audio_clip],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        },
        // Вторая часть обрезает клип за его правым краем: такая обрезка невозможна.
        EditorCommand::TrimClip {
            clip: test.video_clip,
            edge: ClipEdge::End,
            at: seconds(30.0),
        },
    ]);
    // Группа обязана отказать целиком и назвать сломанную часть.
    let error = test
        .controller
        .apply(group)
        .expect_err("группа с невозможной частью должна отказать");
    // Проверяем причину: отказала вторая часть группы.
    assert!(matches!(error, CommandError::Group { part: 1, .. }));
    // Документ не изменился: удаление из первой части не применилось.
    assert_eq!(test.controller.document(), &document_before);
    // Ревизия не выросла.
    assert_eq!(test.controller.revision(), revision_before);
}

// Проверяем, что успешная группа применяет все части и двигает ревизию один раз.
#[test]
fn group_applies_every_part_with_one_revision() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем ревизию до группы.
    let revision_before = test.controller.revision();
    // Собираем группу из двух независимых правок.
    let outcome = test
        .controller
        .apply(EditorCommand::Group(vec![
            // Ускоряем видеоклип вдвое.
            EditorCommand::SetClipSpeeds {
                paces: vec![crate::model::project::ClipPace {
                    clip: test.video_clip,
                    speed: Speed::from_multiplier(2.0)
                        .expect("скорость 2x допустима")
                        .into(),
                }],
                gap: crate::model::project::GapPolicy::Keep,
                links: crate::model::project::LinkPolicy::PreserveLinks,
            },
            // Скрываем видеодорожку.
            EditorCommand::SetTrackState {
                track: test.video_track,
                state: TrackState::Visibility(false),
            },
        ]))
        .expect("группа из двух допустимых правок должна пройти");
    // Ревизия выросла ровно на один шаг: группа — это одно изменение документа.
    assert_eq!(outcome.revision().value(), revision_before.value() + 1);
    // Описание изменения называет обе части в порядке команд.
    assert_eq!(
        outcome.change(),
        &DocumentChange::Group(vec![
            DocumentChange::ClipSpeedChanged {
                clip: test.video_clip
            },
            DocumentChange::TrackStateChanged {
                track: test.video_track
            },
        ])
    );
    // Первая правка дошла до документа: скорость клипа стала двойной.
    let clip = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("клип теста существует");
    // Диапазон источника сохранён, длина на таймлайне сократилась вдвое.
    assert_eq!(clip.timeline(), range(0.0, 2.0));
    // Вторая правка тоже дошла до документа: дорожка скрыта.
    // Ищем дорожку по идентификатору, а не по позиции в списке.
    let hidden = test
        .controller
        .document()
        .tracks()
        .iter()
        .find(|track| track.id() == test.video_track);
    // Флаг видимости выключен.
    assert_eq!(hidden.map(|track| track.visible()), Some(false));
}

// Проверяем, что повторное значение не меняет документ и не тратит ревизию.
#[test]
fn repeated_value_does_not_change_document() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем ревизию до команд с уже действующими значениями.
    let revision_before = test.controller.revision();
    // Записываем тот же стиль, что уже стоит на клипе.
    let same_style = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("клип теста существует")
        .style()
        .clone();
    // Команда подтверждает уже действующее значение.
    let style_outcome = test
        .controller
        .apply(EditorCommand::SetClipStyle {
            clip: test.video_clip,
            style: same_style,
        })
        .expect("та же команда не является ошибкой");
    // Описание изменения говорит, что документ остался прежним.
    assert_eq!(style_outcome.change(), &DocumentChange::Unchanged);
    // Записываем ту же скорость, что уже стоит на клипе.
    let speed_outcome = test
        .controller
        .apply(EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip: test.video_clip,
                speed: Speed::NORMAL.into(),
            }],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
        })
        .expect("та же скорость не является ошибкой");
    // Скорость тоже не изменила документ.
    assert_eq!(speed_outcome.change(), &DocumentChange::Unchanged);
    // Записываем те же настройки проекта.
    let settings_outcome = test
        .controller
        .apply(EditorCommand::EditProjectSettings {
            edits: vec![SettingsEdit::FrameRate(
                ProjectSettings::default().frame_rate(),
            )],
        })
        .expect("те же настройки не являются ошибкой");
    // Настройки не изменили документ.
    assert_eq!(settings_outcome.change(), &DocumentChange::Unchanged);
    // Ревизия не выросла ни на одной команде-пустышке.
    assert_eq!(test.controller.revision(), revision_before);
}

// Проверяем, что команда по устаревшему идентификатору отклоняется с причиной.
#[test]
fn stale_identifier_reports_reason() {
    // Собираем документ теста.
    let mut test = test_document();
    // Удаляем видеоклип допустимой командой.
    let deleted = apply_ok(
        &mut test.controller,
        EditorCommand::DeleteClips {
            clips: vec![test.video_clip],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        },
    );
    // Описание изменения называет именно удалённый клип.
    assert_eq!(
        deleted,
        DocumentChange::ClipsDeleted {
            clips: vec![test.video_clip]
        }
    );
    // Команда по удалённому клипу получает точную причину, а не тихий пропуск.
    assert_eq!(
        test.controller.apply(EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip: test.video_clip,
                speed: Speed::NORMAL.into()
            }],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
        }),
        Err(CommandError::Clip(ClipOpError::ClipNotFound))
    );
}

// Проверяем, что маркеры живут в документе и адресуются устойчивым идентификатором.
#[test]
fn marker_commands_change_the_document() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем ревизию до команд маркеров.
    let revision_before = test.controller.revision();
    // Ставим маркер на второй секунде.
    let added = apply_ok(
        &mut test.controller,
        EditorCommand::AddMarker { at: seconds(2.0) },
    );
    // Описание изменения называет новый маркер.
    let DocumentChange::MarkerAdded { marker } = added else {
        panic!("вставка маркера обязана вернуть маркер");
    };
    // Ревизия выросла: документ изменился.
    assert_eq!(
        test.controller.revision().value(),
        revision_before.value() + 1
    );
    // Второй маркер в том же кадре отклоняется: на линейке он был бы неразличим.
    assert_eq!(
        test.controller
            .apply(EditorCommand::AddMarker { at: seconds(2.0) }),
        Err(CommandError::Marker(
            crate::model::marker::MarkerOpError::DuplicateInFrame
        ))
    );
    // Сдвигаем маркер на пятую секунду.
    apply_ok(
        &mut test.controller,
        EditorCommand::MoveMarker {
            marker,
            at: seconds(5.0),
        },
    );
    // Документ показывает маркер на новом месте.
    assert_eq!(marker_time(&test.controller, marker), seconds(5.0));
    // Снятие маркера с линейки описывается своим изменением.
    let removed = apply_ok(&mut test.controller, EditorCommand::DeleteMarker { marker });
    // Описание изменения называет снятый маркер.
    assert_eq!(removed, DocumentChange::MarkerDeleted { marker });
    // Повторное снятие отклоняется с точной причиной.
    assert_eq!(
        test.controller
            .apply(EditorCommand::DeleteMarker { marker }),
        Err(CommandError::Marker(
            crate::model::marker::MarkerOpError::MarkerNotFound
        ))
    );
}

// Проверяем, что клип не переезжает на дорожку чужого вида.
#[test]
fn move_rejects_incompatible_track() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем документ до попыток переезда.
    let document_before = test.controller.document().clone();
    // Видео не встаёт на текстовую дорожку.
    assert_eq!(
        test.controller.apply(EditorCommand::MoveClip {
            clip: test.video_clip,
            to_track: test.text_track,
            start: Time::ZERO,
        }),
        Err(CommandError::Clip(ClipOpError::TrackKindMismatch))
    );
    // Звук не встаёт на видеодорожку.
    assert_eq!(
        test.controller.apply(EditorCommand::MoveClip {
            clip: test.audio_clip,
            to_track: test.video_track,
            start: Time::ZERO,
        }),
        Err(CommandError::Clip(ClipOpError::TrackKindMismatch))
    );
    // Видео не встаёт на звуковую дорожку.
    assert_eq!(
        test.controller.apply(EditorCommand::MoveClip {
            clip: test.video_clip,
            to_track: test.audio_track,
            start: Time::ZERO,
        }),
        Err(CommandError::Clip(ClipOpError::TrackKindMismatch))
    );
    // Документ остался прежним: несовместимый переезд не оставил следов.
    assert_eq!(test.controller.document(), &document_before);
}

// Проверяем, что переезд и обрезка сохраняют длительность и порядок клипа.
#[test]
fn move_and_trim_keep_clip_consistency() {
    // Собираем документ теста.
    let mut test = test_document();
    // Переносим видеоклип на шестую секунду той же дорожки.
    apply_ok(
        &mut test.controller,
        EditorCommand::MoveClip {
            clip: test.video_clip,
            to_track: test.video_track,
            start: seconds(6.0),
        },
    );
    // Клип стоит на новом месте и сохранил длительность.
    let clip = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("клип теста существует");
    // Начало клипа совпадает с новым временем.
    assert_eq!(clip.start(), seconds(6.0));
    // Длительность и точка входа в материал не изменились: переезд не режет клип.
    assert_eq!(clip.duration(), seconds(4.0));
    // Обрезаем правый край на секунду.
    apply_ok(
        &mut test.controller,
        EditorCommand::TrimClip {
            clip: test.video_clip,
            edge: ClipEdge::End,
            at: seconds(9.0),
        },
    );
    // Клип стал короче на секунду.
    let clip = test
        .controller
        .document()
        .clip(test.video_clip)
        .expect("клип теста существует");
    // Новый конец клипа совпадает с позицией обрезки.
    assert_eq!(clip.end(), seconds(9.0));
    // Точка входа в материал не сдвинулась: правый край её не меняет.
    assert_eq!(clip.source_start(), seconds(2.0));
}

// Переезд в ту же точку той же дорожки не создаёт изменение.
#[test]
fn move_to_the_same_place_is_noop() {
    // Собираем документ теста.
    let mut test = test_document();
    // Запоминаем ревизию до команды-пустышки.
    let revision_before = test.controller.revision();
    // Переносим клип туда, где он уже стоит.
    let outcome = test
        .controller
        .apply(EditorCommand::MoveClip {
            clip: test.video_clip,
            to_track: test.video_track,
            start: Time::ZERO,
        })
        .expect("переезд в ту же точку не является ошибкой");
    // Описание изменения говорит, что документ остался прежним.
    assert_eq!(outcome.change(), &DocumentChange::Unchanged);
    // Ревизия не выросла.
    assert_eq!(test.controller.revision(), revision_before);
}

// Читаем время маркера из документа по его идентификатору.
fn marker_time(controller: &Viewer, marker_id: MarkerId) -> Time {
    // Ищем маркер среди маркеров документа.
    controller
        .document()
        .markers()
        .iter()
        .find(|marker| marker.id() == marker_id)
        .expect("маркер теста существует на линейке")
        .at()
}

// Проверяем, что команда настроек проекта действительно меняет документ.
#[test]
fn project_settings_command_changes_document() {
    // Собираем документ теста.
    let mut test = test_document();
    // Берём настройки вертикального проекта: кадр 1080×1920 при 25 кадрах в секунду.
    let vertical = ProjectSettings::new(
        // Размер вертикального кадра.
        FrameSize::new(1080, 1920).expect("размер кадра задан верно"),
        // Двадцать пять кадров в секунду.
        FrameRate::whole(25).expect("частота кадров задана верно"),
        // Звук проекта остаётся обычным.
        Default::default(),
    );
    // Применяем команду замены настроек.
    let outcome = test
        .controller
        .apply(EditorCommand::EditProjectSettings {
            edits: vertical.edits_since(ProjectSettings::default()),
        })
        .expect("замена настроек проекта должна пройти");
    // Описание изменения говорит о смене настроек.
    assert_eq!(outcome.change(), &DocumentChange::SettingsChanged);
    // Документ показывает новые настройки.
    assert_eq!(
        test.controller.document().settings().label(),
        "1080×1920 25fps"
    );
}

// Relink меняет только source path: прежние клипы и устойчивый MediaId остаются на месте.
#[test]
fn relink_media_source_is_undoable_without_replacing_clips() {
    let mut test = test_document();
    let clip_before = test.controller.document().clip(test.video_clip).cloned();
    let outcome = test
        .controller
        .apply(EditorCommand::RelinkMediaSource {
            media: test.video_source,
            path: "/replacement/clip.mp4".to_owned(),
        })
        .expect("relink existing source must succeed");
    assert_eq!(
        outcome.change(),
        &DocumentChange::MediaSourceRelinked {
            media: test.video_source
        }
    );
    assert_eq!(
        test.controller
            .document()
            .media_source(test.video_source)
            .and_then(|source| source.asset_path()),
        Some("/replacement/clip.mp4")
    );
    assert_eq!(
        test.controller.document().clip(test.video_clip).cloned(),
        clip_before
    );
    assert!(test.controller.undo().is_ok());
    assert_eq!(
        test.controller
            .document()
            .media_source(test.video_source)
            .and_then(|source| source.asset_path()),
        None
    );
}
