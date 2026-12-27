//! Обрезка края: геометрия края, прилипание и связанная пара.
//!
//! Обрезка тянет **один** край клипа, за который взялся пользователь: тело плашки и её края
//! различаются зонами захвата (`grab`). При включённой связи правка идёт дальше — участники
//! связи двигают тот же край на ту же величину таймлайна, поэтому пара видео и звука остаётся
//! синхронной. Если участник связи поехать не может, вся правка отклоняется и называет причину:
//! наполовину обрезанная пара хуже отказа.
//!
//! Магнит главной дорожки везёт за правым краем хвост дорожки: так обрезка не оставляет дыры.

// Импортируем край клипа: обрезка бывает только у двух границ.
use crate::model::project::ClipEdge;
// Импортируем план правки и правку связанной пары.
use crate::model::project::{EditPlan, LinkPolicy, RippleEdit, RipplePlan};
// Импортируем план размещения: по нему видно, свободен ли край.
use crate::model::project::Placement;
// Импортируем документ: по нему проверяется край.
use crate::model::project::Project;
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::ClipId;
// Импортируем точное время: край стоит во времени документа.
use crate::model::time::Time;
// Импортируем состояние интерфейса: жест живёт в нём.
use crate::state::UiState;
// Импортируем состояние активного жеста.
use crate::state::drag::TimelineDrag;
// Импортируем вид цели прилипания для направляющей линии.
use crate::state::timeline::SnapGuide;
// Импортируем прилипание времени и сбор целей.
use crate::timeline::snap::{home_is_closer, snap_time, targets};
// Импортируем видимое окно времени: через него порог прилипания переводится во время.
use crate::timeline::view::TimelineView;
// Импортируем действия интерфейса: панель отправляет их владельцу документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем шаг плана правки: им описывается обрезка связанной пары.
use crate::model::project::EditStep;
// Импортируем действия и режимы монтажа из родительского модуля жеста.
use super::{DragStep, EditModes, actions_for_steps};

// Считаем предпросмотр обрезки и решаем, что отправить документу.
pub(super) fn advance(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // Документ: по нему проверяется край.
    project: &Project,
    // Видимое окно времени: через него порог прилипания переводится во время.
    view: TimelineView,
    // Время под курсором в текущем кадре.
    pointer_time: Time,
    // Какой край тянут.
    edge: ClipEdge,
    // Режимы монтажа: прилипание и магнит.
    modes: EditModes,
) -> DragStep {
    // Плейхед — тоже цель прилипания, а живёт он в состоянии плеера.
    let playhead = state.player.playhead();
    // Читаем жест: он держит стартовые значения.
    let Some(drag) = state.timeline.drag() else {
        // Жеста нет: считать нечего.
        return DragStep::Idle;
    };
    // Сдвиг края не ограничен началом проекта: край может уехать левее клипа,
    // а отрицательное время отклоняет сам план обрезки, называя причину.
    let raw_shift = drag.shift(pointer_time);
    // Новое положение края без прилипания.
    let requested_at = drag.trim_target(raw_shift);
    // Прилипаем край к важным точкам: тянут именно край, поэтому притягивается он сам.
    let (at, guide, shift) = snap_edge(
        project,
        view,
        playhead,
        drag,
        requested_at,
        raw_shift,
        modes,
    );
    // План правки: связанная пара, магнит или обычная обрезка одного клипа.
    // Считается он на неизменяемом жесте, поэтому результат собирается в значения.
    let (at, plan) = reach(project, drag, edge, at, modes);
    // Записываем направляющую линию прилипания: её рисует панель.
    super::set_snap_guide(state, guide);
    // Применяем план к состоянию жеста и собираем команды.
    apply(state, plan, shift, edge, at)
}

// Решение по обрезке: что именно уйдёт документу.
#[derive(Debug)]
enum TrimPlan {
    // Один клип обрезается обычным путём: место свободно.
    Single,
    // Правка идёт шагами плана: связанная пара или хвост магнита.
    Steps(Vec<EditStep>),
    // Место занято: обрезка наружу задела бы соседа.
    Blocked {
        // Клип, который мешает.
        by: ClipId,
    },
    // Правка не описывает монтаж: причина та же, что у команды.
    Refused(crate::model::project::ClipOpError),
}

impl TrimPlan {
    fn is_possible(&self) -> bool {
        matches!(self, Self::Single | Self::Steps(_))
    }
}

/// План правки до самого дальнего места, куда край может дойти.
///
/// Мышь легко уносится за конец материала или за соседа. Край в этом случае встаёт вплотную
/// к пределу, а не замирает там, где его застал прошлый кадр. Место ищется делением пополам
/// между нынешним краем, где всё заведомо допустимо, и тем, куда тянут.
fn reach(
    project: &Project,
    drag: &TimelineDrag,
    edge: ClipEdge,
    at: Time,
    modes: EditModes,
) -> (Time, TrimPlan) {
    let wanted = plan_trim(project, drag, edge, at, modes);
    if wanted.is_possible() {
        return (at, wanted);
    }
    let anchor = drag.trim_anchor_time();
    let resting = plan_trim(project, drag, edge, anchor, modes);
    if !resting.is_possible() {
        // Дело не в расстоянии: дорожка заперта или пара не правится. Эту причину и называем,
        // а не ту, в которую упёрлась бы дальняя точка.
        return (anchor, resting);
    }
    let (mut possible, mut impossible) = (anchor.ticks(), at.ticks());
    let mut reached = resting;
    while possible.abs_diff(impossible) > 1 {
        let middle = possible + (impossible - possible) / 2;
        let plan = plan_trim(project, drag, edge, Time::from_ticks(middle), modes);
        if plan.is_possible() {
            possible = middle;
            reached = plan;
        } else {
            impossible = middle;
        }
    }
    (Time::from_ticks(possible), reached)
}

// Считаем план обрезки: магнит или обычный путь.
//
// Магнит считает правку целиком сам: и хвост дорожки, и участников связи. Он же проверяет край —
// с оглядкой на тех, кто уедет вместе с ним. Обычный путь проверяет край без исключений:
// там соседи действительно остаются на месте.
fn plan_trim(
    // Документ: по нему проверяется край и хвост дорожки.
    project: &Project,
    // Активный жест: опорный клип и его положение.
    drag: &TimelineDrag,
    // Какой край тянут.
    edge: ClipEdge,
    // Позиция края после прилипания.
    at: Time,
    // Режимы монтажа.
    modes: EditModes,
) -> TrimPlan {
    // Клип, за край которого потянули.
    let clip = drag.primary();
    // Магнит везёт за краем хвост дорожки: он сам скажет, относится ли правка к нему.
    if modes.magnet {
        // Спрашиваем магнит: он считает и хвост, и участников связи.
        match project.ripple_plan(
            RippleEdit::Trim {
                // Клип, у которого двигают край.
                clip,
                // Край тот, за который потянули.
                edge,
                // Новая позиция края на таймлайне.
                at,
                // Прежнее положение края: от него считается сдвиг хвоста.
                edge_before: drag.trim_anchor_time(),
                // Снимок клипов снят на момент нажатия: по нему магнит считает хвост.
                snapshot: drag.snapshot(),
                // Политика связи: выключенная связь оставляет партнёров хвоста на месте.
            },
            LinkPolicy::of(modes.linked),
        ) {
            // Магнит взял правку: план уже содержит и обрезку, и пару, и хвост.
            RipplePlan::Applied(plan) => {
                // Разбираем ответ магнита.
                return match plan {
                    // Место занято: обрезка наружу задела бы соседа, который остаётся на месте.
                    EditPlan::Blocked { by } => TrimPlan::Blocked { by },
                    // Правка невозможна: причина та же, что у команды.
                    EditPlan::Refused(error) => TrimPlan::Refused(error),
                    // Магнит посчитал шаги: они уходят одним действием.
                    EditPlan::Steps(steps) => TrimPlan::Steps(steps),
                };
            }
            // Магнит не про эту правку: работает обычный путь ниже.
            RipplePlan::NotApplicable => {}
        }
    }
    // Край основного клипа проверяется один раз, без исключений: соседи остаются на месте.
    // Без этой проверки невалидный край показывался бы успешным предпросмотром, а команда
    // отвалилась бы потом — молча и уже после того, как пользователь отпустил кнопку.
    match project.plan_trim(clip, edge, at, &[]) {
        // Сосед мешает: обрезка наружу задела бы следующего клипа.
        Placement::Blocked { by } => return TrimPlan::Blocked { by },
        // Правка невозможна: причина та же, что у команды.
        Placement::Refused(error) => return TrimPlan::Refused(error),
        // Край сдвигается свободно: собираем шаги правки.
        Placement::Free => {}
    }
    // Участники связи обрезаются вместе с клипом: пара не должна разъехаться. Связь выключена —
    // план пары не спрашивается вовсе: выключенный переключатель обязан менять поведение.
    let partner_steps = if modes.linked {
        // Считаем обрезку участников связи: ничего, кроме пары, не двигается.
        match project.plan_partner_trims(clip, edge, at) {
            // Участник связи не может поехать: вся правка отклоняется.
            EditPlan::Blocked { by } => return TrimPlan::Blocked { by },
            // Участник связи отказал по причине модели: причина та же, что у команды.
            EditPlan::Refused(error) => return TrimPlan::Refused(error),
            // Связанных участников нет или их шаги посчитаны.
            EditPlan::Steps(partner_steps) => partner_steps,
        }
    } else {
        // Связь выключена: пара не участвует.
        Vec::new()
    };
    // Связанной пары нет: обрезается только клип, за край которого взялись.
    if partner_steps.is_empty() {
        // Обрезается только клип, за край которого взялись.
        return TrimPlan::Single;
    }
    // Связанная пара: к обрезке самого клипа добавляются шаги партнёров.
    let mut steps = vec![EditStep::Trim { clip, edge, at }];
    // Шаги участников идут после правки самого клипа.
    steps.extend(partner_steps);
    // Отдаём план одного действия.
    TrimPlan::Steps(steps)
}

// Прилипаем край клипа к важным точкам таймлайна.
//
// Тянется именно край, поэтому притягивается он сам: у обрезки нет второй границы, которую
// пользователь двигал бы одновременно. Свои прежние границы в цели не попадают.
fn snap_edge(
    // Документ: из него собираются цели прилипания.
    project: &Project,
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Время плейхеда: оно тоже цель прилипания.
    playhead: Time,
    // Активный жест: опорный клип жеста.
    drag: &TimelineDrag,
    // Запрошенная позиция края.
    requested_at: Time,
    // Запрошенный сдвиг жеста: он пересчитывается после прилипания.
    raw_shift: Time,
    // Режимы монтажа.
    modes: EditModes,
) -> (Time, Option<SnapGuide>, Time) {
    let on_grid = super::frame_shift(project, drag.trim_anchor_time(), raw_shift);
    if !modes.snapping {
        return (drag.trim_target(on_grid), None, on_grid);
    }
    // Свои границы не притягивают, а связанный звук обрезается вместе с клипом.
    let moving = project.with_partners(&[drag.primary()], LinkPolicy::of(modes.linked));
    // Собираем цели прилипания из документа.
    let targets = targets(project, playhead, &moving);
    // Прилипаем край клипа: притягивается именно тот край, за который потянули.
    let snapped = snap_time(view, requested_at, &targets, modes.snap_threshold_px);
    // Поправка прилипания: разница между притянутым и запрошенным краем.
    let correction = Time::from_ticks(snapped.at.ticks().saturating_sub(requested_at.ticks()));
    // Сдвиг жеста меняется на ту же поправку.
    let shift = Time::from_ticks(raw_shift.ticks().saturating_add(correction.ticks()));
    // Направляющая линия показывает, к чему притянулся край.
    let target = snapped.target.filter(|_| !home_is_closer(raw_shift, shift));
    let guide = target.map(|target| SnapGuide {
        // Время цели.
        at: target.at,
        // Вид цели: по нему выбирается цвет линии.
        kind: target.kind,
    });
    if guide.is_none() {
        // Без цели край встаёт на сетку кадров.
        return (drag.trim_target(on_grid), None, on_grid);
    }
    // Отдаём притянутый край, направляющую линию и сдвиг жеста.
    (snapped.at, guide, shift)
}

// Применяем план обрезки к состоянию жеста и собираем команды.
fn apply(
    // Состояние интерфейса: активный жест.
    state: &mut UiState,
    // План правки.
    plan: TrimPlan,
    // Сдвиг жеста после прилипания: по нему панель рисует предпросмотр края.
    shift: Time,
    // Какой край тянут.
    edge: ClipEdge,
    // Позиция края на таймлайне после прилипания.
    at: Time,
) -> DragStep {
    // Берём жест на изменение: решение уже посчитано по документу.
    let Some(drag) = state.timeline.drag_mut() else {
        // Жест закрылся между расчётом и применением: команд не будет.
        return DragStep::Idle;
    };
    // Разбираем план обрезки.
    match plan {
        // Край одного клипа можно двигать: предпросмотр считает панель по сдвигу.
        TrimPlan::Single => {
            // Предпросмотр края считает панель по сдвигу.
            drag.set_preview(shift, 0, Vec::new(), None);
            // Сбрасываем прошлый отказ.
            drag.set_refusal(None);
            // Повторная команда с тем же сдвигом не нужна.
            if !drag.should_send() {
                // Ничего не изменилось.
                return DragStep::Idle;
            }
            // Отмечаем сдвиг отправленным.
            drag.mark_sent();
            // Отправляем обрезку: одна команда на кадр движения.
            DragStep::Commands(vec![EditorAction::Preview(EditorCommand::TrimClip {
                // Клип, у которого двигают край.
                clip: drag.primary(),
                // Край тот, за который потянули.
                edge,
                // Новая позиция края на таймлайне.
                at,
            })])
        }
        // Шаги плана: связанная пара или хвост магнита.
        TrimPlan::Steps(steps) => {
            // Предпросмотр края считает панель по сдвигу.
            drag.set_preview(shift, 0, Vec::new(), None);
            // Сбрасываем прошлый отказ.
            drag.set_refusal(None);
            // Повторная команда с тем же сдвигом не нужна.
            if !drag.should_send() {
                // Ничего не изменилось.
                return DragStep::Idle;
            }
            // Отмечаем сдвиг отправленным.
            drag.mark_sent();
            // Переводим шаги плана в команды документа.
            DragStep::Commands(actions_for_steps(&steps))
        }
        // Сосед мешает: показываем конфликт.
        TrimPlan::Blocked { by } => {
            // Предпросмотра нет: показываем конфликт.
            drag.set_preview(shift, 0, Vec::new(), Some(by));
            // Отказ объяснять нечего: конфликт виден.
            drag.set_refusal(None);
            // Команд не будет.
            DragStep::Blocked
        }
        // Правка невозможна: объясняем причину при отпускании.
        TrimPlan::Refused(error) => {
            // Предпросмотра нет.
            drag.set_preview(shift, 0, Vec::new(), None);
            // Запоминаем причину отказа.
            drag.set_refusal(Some(error));
            // Команд не будет.
            DragStep::Blocked
        }
    }
}

// Тесты планирования обрезки: край основного клипа проверяется до плана связанной пары.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля обрезки.
    use super::*;
    use crate::test_support::DirectEdits;
    // Импортируем устойчивые идентификаторы дорожек: документ теста адресует их значениями.
    use crate::model::ids::TrackId;
    // Импортируем причину отказа модели: тесты проверяют её вид, а не текст.
    use crate::model::project::ClipOpError;
    // Импортируем вид материала и описание клипа: документ теста собирается настоящими командами.
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Speed, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;

    // Секунды теста в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Кладём клип заданного интервала на дорожку.
    fn add_clip(
        // Документ теста.
        project: &mut Project,
        // Дорожка клипа.
        track: TrackId,
        // Источник материала.
        source: crate::model::ids::MediaId,
        // Начало и конец клипа в секундах.
        span: (f64, f64),
    ) -> ClipId {
        // Поток выбирается видом источника: звуковой клип берёт волну, а не кадры.
        let stream = project
            .media_source(source)
            .expect("источник теста существует")
            .kind();
        // Описание медиаклипа с началом материала с нуля.
        let spec = ClipSpec::media(
            "clip",
            source,
            TimeRange::new(secs(span.0), secs(span.1)).expect("интервал верен"),
            Time::ZERO,
            Speed::NORMAL,
        )
        .with_stream(stream);
        // Кладём клип и отдаём его идентификатор.
        project
            .add_clip(track, spec)
            .expect("клип теста добавляется")
    }

    // Документ с длинным роликом, коротким голосом и запасом материала у голоса.
    //
    // Материал ролика израсходован целиком, а у голоса есть запас: поэтому правка, невозможная
    // для ролика, вполне возможна для его связанного партнёра. Именно этот перекос и проверяется.
    fn project_with_uneven_material(
        // Длительность материала ролика: от неё зависит, где его правка упирается в предел.
        video_source_secs: f64,
    ) -> (Project, ClipId, ClipId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт ролик.
        let video = project.add_track(TrackKind::Video, "V1");
        // Звуковая дорожка несёт голос.
        let audio = project.add_track(TrackKind::Audio, "A1");
        // Материал ролика длится столько, сколько задал тест.
        let video_source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(video_source_secs))
            .expect("источник теста добавляется");
        // Материал голоса длится заметно дольше своего клипа.
        let audio_source = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(30.0))
            .expect("источник теста добавляется");
        // Ролик занимает двенадцать секунд и забирает материал целиком.
        let video_clip = add_clip(&mut project, video, video_source, (0.0, 12.0));
        // Голос занимает шесть секунд: у него остаётся запас.
        let audio_clip = add_clip(&mut project, audio, audio_source, (0.0, 6.0));
        // Связываем пару: обрезка ролика обязана затронуть голос.
        project
            .link_clips(&[video_clip, audio_clip])
            .expect("пара связывается");
        // Отдаём документ и оба клипа пары.
        (project, video_clip, audio_clip)
    }

    // Жест обрезки правого края ролика на документе.
    //
    // Снимок берётся тем же способом, что и в настоящем жесте: положения всех клипов документа
    // на момент нажатия. Хвост дорожки и участников связи из него выбирает магнит.
    fn trim_drag(
        // Документ: по нему берутся положения клипов.
        project: &Project,
        // Клип, у которого тянут край.
        clip: ClipId,
    ) -> TimelineDrag {
        // Положение клипа на момент нажатия.
        let anchor = crate::model::project::PlannedClip {
            // Клип, у которого тянут край.
            clip,
            // Дорожка ролика в списке отображения.
            track_index: project
                .tracks()
                .iter()
                .position(|track| track.clip(clip).is_some())
                .expect("дорожка клипа есть"),
            // Начало клипа на момент нажатия.
            start: project.clip(clip).expect("клип есть").start(),
            duration: Time::ZERO,
        };
        // Прежнее положение правого края: от него считается сдвиг хвоста.
        let edge_before = project.clip(clip).expect("клип есть").end();
        // Собираем жест обрезки: снимок снимается на момент нажатия.
        TimelineDrag::begin_trim(
            // Время под курсором в момент нажатия.
            edge_before,
            // Клип, у которого тянут край.
            clip,
            // Положение клипа на момент нажатия.
            anchor,
            // Тянем правый край.
            ClipEdge::End,
            // Положение края на момент нажатия.
            edge_before,
            // Снимок документа на момент нажатия: хвост и пары выбирает магнит.
            project.clip_snapshot(),
        )
    }

    // Документ с двумя связанными парами: ролики на главной дорожке, голоса внизу.
    fn project_with_two_linked_pairs() -> (Project, ClipId, ClipId) {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка — главная: на ней два ролика.
        let video = project.add_track(TrackKind::Video, "V1");
        // Звуковая дорожка несёт голоса.
        let audio = project.add_track(TrackKind::Audio, "A1");
        // Материалы длятся дольше проекта.
        let video_source = project
            .add_media_source("Shot.mp4", MediaKind::Video, secs(30.0))
            .expect("источник теста добавляется");
        // Звуковой материал.
        let audio_source = project
            .add_media_source("Voice.wav", MediaKind::Audio, secs(30.0))
            .expect("источник теста добавляется");
        // Первый ролик занимает первые две секунды.
        let first_video = add_clip(&mut project, video, video_source, (0.0, 2.0));
        // Второй ролик идёт за ним вплотную.
        let second_video = add_clip(&mut project, video, video_source, (2.0, 4.0));
        // Голоса стоят ровно под роликами.
        let first_voice = add_clip(&mut project, audio, audio_source, (0.0, 2.0));
        let second_voice = add_clip(&mut project, audio, audio_source, (2.0, 4.0));
        // Связываем обе пары.
        project
            .link_clips(&[first_video, first_voice])
            .expect("первая пара связывается");
        project
            .link_clips(&[second_video, second_voice])
            .expect("вторая пара связывается");
        // Возвращаем документ и клипы, которые понадобятся проверкам.
        (project, first_video, second_voice)
    }

    // Проверяем, что обрезка с магнитом везёт хвост вместе с его связанным партнёром.
    //
    // Хвост едет по главной дорожке, а партнёр живёт на другой: без шага для партнёра пара
    // разошлась бы по времени, и синхронность потерялась бы незаметно.
    #[test]
    fn magnet_trim_carries_the_partner_of_the_tail() {
        // Документ с двумя связанными парами.
        let (project, first_video, second_voice) = project_with_two_linked_pairs();
        // Жест тянет правый край первого ролика: обрезка до одной секунды.
        // Хвост дорожки — второй ролик: он и его пара поедут за краем. Хвост магнит выбирает
        // сам по снимку документа, поэтому здесь достаточно самого жеста.
        let drag = trim_drag(&project, first_video);
        // Планируем обрезку при включённых связи и магните.
        let plan = plan_trim(
            &project,
            &drag,
            ClipEdge::End,
            secs(1.0),
            EditModes {
                // Прилипание в тесте не участвует.
                snapping: false,
                // Магнит везёт хвост дорожки.
                magnet: true,
                // Связь включена: план пары спрашивается.
                linked: true,
                // Порог прилипания не участвует.
                snap_threshold_px: 0.0,
                ..EditModes::default()
            },
        );
        // Разбираем шаги плана.
        let steps = match plan {
            TrimPlan::Steps(steps) => steps,
            other => panic!("ожидался план обрезки, получено {other:?}"),
        };
        // Голос второго ролика едет на ту же секунду назад, что и его ролик.
        assert!(
            steps.iter().any(|step| matches!(
                step,
                EditStep::Move { clip, start, .. }
                    if *clip == second_voice && *start == secs(1.0)
            )),
            "голос хвоста не поехал вместе с роликом: {steps:?}"
        );
    }

    // Проверяем, что невозможный край основного клипа отклоняет правку до плана пары.
    //
    // Партнёр эту правку выдержал бы: у голоса есть запас материала. Без проверки края
    // пользователь увидел бы успешный предпросмотр, а команда отвалилась бы на подтверждении.
    #[test]
    fn impossible_primary_edge_is_refused_before_the_pair() {
        // Документ с материалом ролика, израсходованным целиком.
        let (project, video_clip, _audio_clip) = project_with_uneven_material(12.0);
        // Жест тянет правый край ролика за конец материала: четырнадцать секунд вместо двенадцати.
        let drag = trim_drag(&project, video_clip);
        // Планируем обрезку при включённой связи.
        let plan = plan_trim(
            &project,
            &drag,
            ClipEdge::End,
            secs(14.0),
            EditModes {
                // Прилипание в тесте не участвует.
                snapping: false,
                // Магнит в тесте не участвует.
                magnet: false,
                // Связь включена: план пары спрашивается.
                linked: true,
                // Порог прилипания не участвует.
                snap_threshold_px: 0.0,
                ..EditModes::default()
            },
        );
        // Отказ называет материал ролика, а не что-то ещё.
        assert!(
            matches!(
                plan,
                TrimPlan::Refused(ClipOpError::SourceRangeExceedsMedia)
            ),
            "невозможный край основного клипа не отклонён"
        );
    }

    // Импортируем состояние дорожки: тест запирает дорожку участника связи.
    use crate::model::project::TrackState;

    // Проверяем, что причина основного клипа видна и при запертой дорожке пары.
    //
    // Порядок разбора важен для пользователя: он взялся за край этого клипа, поэтому и узнать
    // должен о его пределе, а не о блокировке чужой дорожки. Проверяются обе ветки — магнит
    // выключен и включён: правило одно для обеих.
    #[test]
    fn primary_reason_wins_over_a_locked_partner_track() {
        // Документ, где материал ролика израсходован целиком.
        let (mut project, video_clip, audio_clip) = project_with_uneven_material(12.0);
        // Дорожка голоса запирается: пара поехать не может.
        let audio_track = project
            .tracks()
            .iter()
            .find(|track| track.clip(audio_clip).is_some())
            .map(|track| track.id())
            .expect("дорожка голоса есть");
        // Замок ставит владелец документа.
        project
            .set_track_state(audio_track, TrackState::Lock(true))
            .expect("дорожка голоса запирается");
        // Жест тянет правый край ролика за конец его материала.
        let drag = trim_drag(&project, video_clip);
        // Разбираем обе ветки: магнит выключен и включён.
        for magnet in [false, true] {
            // Планируем обрезку при включённой связи.
            let plan = plan_trim(
                &project,
                &drag,
                ClipEdge::End,
                secs(14.0),
                EditModes {
                    // Прилипание в тесте не участвует.
                    snapping: false,
                    // Магнит в этой ветке проверки.
                    magnet,
                    // Связь включена: план пары спрашивается после края.
                    linked: true,
                    // Порог прилипания не участвует.
                    snap_threshold_px: 0.0,
                    ..EditModes::default()
                },
            );
            // Причина называет предел материала ролика, а не замок на дорожке пары.
            assert!(
                matches!(
                    plan,
                    TrimPlan::Refused(ClipOpError::SourceRangeExceedsMedia)
                ),
                "магнит {magnet}: причина отказа спрятана за планом пары: {plan:?}"
            );
        }
    }

    // Проверяем, что занятое место у основного клипа тоже отклоняет правку до плана пары.
    #[test]
    fn blocked_primary_edge_is_reported_before_the_pair() {
        // Документ с запасом материала у ролика: правку ограничит место, а не материал.
        let (mut project, video_clip, _audio_clip) = project_with_uneven_material(20.0);
        // Ставим соседа вплотную за роликом: обрезка наружу задела бы его.
        let video_track = project
            .tracks()
            .iter()
            .find(|track| track.clip(video_clip).is_some())
            .map(|track| track.id())
            .expect("дорожка ролика есть");
        // Второй ролик занимает место сразу за первым.
        let neighbour_source = project
            .add_media_source("Second.mp4", MediaKind::Video, secs(30.0))
            .expect("источник теста добавляется");
        // Сосед стоит вплотную: двенадцать секунд — его начало.
        add_clip(&mut project, video_track, neighbour_source, (12.0, 14.0));
        // Жест растягивает правый край ролика в соседа.
        let drag = trim_drag(&project, video_clip);
        // Планируем обрезку при включённой связи.
        let plan = plan_trim(
            &project,
            &drag,
            ClipEdge::End,
            secs(13.0),
            EditModes {
                // Прилипание в тесте не участвует.
                snapping: false,
                // Магнит в тесте не участвует.
                magnet: false,
                // Связь включена: план пары спрашивается.
                linked: true,
                // Порог прилипания не участвует.
                snap_threshold_px: 0.0,
                ..EditModes::default()
            },
        );
        // Помеха названа клипом-соседом, а не спрятана за планом пары.
        assert!(
            matches!(plan, TrimPlan::Blocked { .. }),
            "занятое место у основного клипа не названо"
        );
    }
}
