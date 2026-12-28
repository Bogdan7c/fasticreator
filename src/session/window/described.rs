//! Описание чтения окна и просьб к нему: имена, входы, права и причины отказа.
use kernel::reasons;
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, NoInput, Right, Value, input_schema,
    output_schema,
    window::{PlayerPlay, PlayerSeek, WindowRange, WindowSelect, WindowShow, WindowState},
};

pub(super) const STATE: &str = "window.state";
pub(super) const SHOW: &str = "window.show";
pub(super) const SELECT: &str = "window.select";
pub(super) const RANGE: &str = "window.range";
pub(super) const PLAY: &str = "player.play";
pub(super) const PAUSE: &str = "player.pause";
pub(super) const SEEK: &str = "player.seek";
pub(super) const LISTEN: &str = "player.listen_without_gaps";

const ACTIONS: [&str; 7] = [SHOW, SELECT, RANGE, PLAY, PAUSE, SEEK, LISTEN];

pub(super) fn is_action(name: &str) -> bool {
    ACTIONS.contains(&name)
}

/// Пустить и остановить можно и под рукой человека: ни жеста, ни набора это не обрывает.
pub(super) fn waits_for_the_hand(action: &str) -> bool {
    !matches!(action, PLAY | PAUSE)
}

/// Не нашлось того, что назвали: объекта нет вовсе, он в другой ветке или в другом монтаже.
const LOST: [&str; 3] = [
    reasons::WINDOW_OTHER_VARIANT,
    reasons::WINDOW_OTHER_MONTAGE,
    operations::reasons::OBJECT_WRONG_KIND,
];

pub(super) fn actions() -> Vec<Capability> {
    use operations::reasons as language;
    let of_player = [
        reasons::PLAYER_NO_DEVICE,
        reasons::PLAYER_NOT_LOADED,
        language::VALUE_OUT_OF_RANGE,
    ];
    vec![
        action(
            SHOW,
            "Показывает в окне место — ветку, монтаж, вид, формат — и открывает в нём правку, маску, булавку, зону, силу, \
             предмет слежения или таблицу. Документ не меняется.",
            input_schema::<WindowShow>(),
            &[
                &LOST[..],
                &[
                    reasons::VARIANT_NOT_FOUND,
                    language::SEQUENCE_GONE,
                    language::LOOK_GONE,
                    language::FORMAT_GONE,
                    reasons::WINDOW_CLIP_OUT_OF_SIGHT,
                    reasons::WINDOW_CANNOT_OPEN,
                ],
            ],
        ),
        action(
            SELECT,
            "Выбирает в окне клипы, переход, маркер, ключи или слова речи. Выбранное видно человеку, но его Delete, пока он сам \
             не щёлкнул, действует на то, что выбирал он.",
            input_schema::<WindowSelect>(),
            &[
                &LOST[..],
                &[
                    language::CLIP_NOT_FOUND,
                    language::TRANSITION_NOT_FOUND,
                    language::MARKER_NOT_FOUND,
                    language::KEY_NOT_FOUND,
                    reasons::WINDOW_SEVERAL_CLIPS,
                    reasons::SPEECH_NOT_HEARD,
                    reasons::SPEECH_NO_WORDS,
                ],
            ],
        ),
        action(
            RANGE,
            "Выделяет в окне отрезок времени или снимает его.",
            input_schema::<WindowRange>(),
            &[&[language::RANGE_EMPTY, language::VALUE_OUT_OF_RANGE]],
        ),
        action(
            PLAY,
            "Пускает показ: с места, до места, с названной скоростью. Уже играет, а условий нет — ничего не меняет.",
            input_schema::<PlayerPlay>(),
            &[
                &of_player,
                &[
                    reasons::PLAYER_NOTHING_TO_PLAY,
                    reasons::PLAYER_SPEED,
                    language::RANGE_EMPTY,
                ],
            ],
        ),
        action(
            PAUSE,
            "Останавливает показ на месте. Уже стоит — ничего не меняет.",
            input_schema::<NoInput>(),
            &[&of_player[..2]],
        ),
        action(
            SEEK,
            "Ставит плейхед на время и останавливает показ. Время стыка, ключа, маркера или слова узнают чтениями.",
            input_schema::<PlayerSeek>(),
            &[&of_player],
        ),
        action(
            LISTEN,
            "Проигрывает монтаж без найденных пауз и запинок, не меняя его. Любая другая просьба к показу возвращает документ.",
            input_schema::<NoInput>(),
            &[
                &of_player[..2],
                &[
                    reasons::SPEECH_NOT_HEARD,
                    reasons::SPEECH_NO_GAPS,
                    reasons::SPEECH_NOT_SHORTENED,
                ],
            ],
        ),
    ]
}

pub(super) fn readings() -> Vec<Capability> {
    vec![Capability {
        kind: CapabilityKind::Query,
        output: output_schema::<WindowState>(),
        rights: vec![Right::ReadProject],
        refusals: vec![reasons::WINDOW_NOT_READY.to_owned()],
        ..action(
            STATE,
            "Что открыто, выбрано и играет в окне и чем занят человек. Окна чтение не будит. Без права read_content в ответе нет \
             ни слов речи, ни имён файлов. Место называют корнем любой ветки: окно открыто на своей.",
            input_schema::<NoInput>(),
            &[],
        )
    }]
}

/// Причина, которая есть у каждой просьбы: человек занят или окно спрятано.
fn action(id: &str, summary: &str, input: Value, refusals: &[&[&str]]) -> Capability {
    let refusals = refusals.iter().copied().flatten();
    let refusals = [&reasons::WINDOW_BUSY].into_iter().chain(refusals);
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Action,
        summary: summary.to_owned(),
        input,
        output: output_schema::<()>(),
        rights: vec![Right::ControlPlayback],
        // Окно у программы одно, и к одной ветке его не привязать.
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.map(|name| (*name).to_owned()).collect(),
    }
}
