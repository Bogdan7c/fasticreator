//! Описание чтения окна и просьб к нему: имена, входы, права и причины отказа.
use kernel::reasons;
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, NoInput, Right, Value, input_schema,
    output_schema,
    window::{PlayerPlay, PlayerSeek, PointAt, SeenWindow, WindowShow, WindowState},
};

pub(super) const STATE: &str = "window.state";
pub(super) const SHOW: &str = "window.show";
pub(super) const POINT: &str = "window.point_at";
pub(super) const PLAY: &str = "player.play";
pub(super) const PAUSE: &str = "player.pause";
pub(super) const SEEK: &str = "player.seek";
pub(super) const LISTEN: &str = "player.listen_without_gaps";

const ACTIONS: [&str; 6] = [SHOW, POINT, PLAY, PAUSE, SEEK, LISTEN];

pub(super) fn is_action(name: &str) -> bool {
    ACTIONS.contains(&name)
}

/// Место и показ меняются под рукой человека, поэтому такая просьба ждёт, пока он не закончит. Указать можно всегда: ничего
/// начатого это не касается.
pub(super) fn waits_for_the_hand(action: &str) -> bool {
    action != POINT
}

pub(super) fn actions() -> Vec<Capability> {
    use operations::reasons as language;
    let place = [
        reasons::VARIANT_NOT_FOUND,
        language::SEQUENCE_GONE,
        language::LOOK_GONE,
        language::FORMAT_GONE,
    ];
    let of_player = [
        reasons::WINDOW_BUSY,
        reasons::PLAYER_NO_DEVICE,
        reasons::PLAYER_NOT_LOADED,
        language::VALUE_OUT_OF_RANGE,
    ];
    vec![
        action(
            SHOW,
            "Показывает в окне другое место: ветку, монтаж, вид, формат или таблицу. То же, что щелчок человека, и вернуться он \
             может тоже одним. Документ не меняется.",
            input_schema::<WindowShow>(),
            &[
                &[reasons::WINDOW_BUSY],
                &place,
                &[language::OBJECT_WRONG_KIND, language::TABLE_NOT_FOUND],
            ],
        ),
        action(
            POINT,
            "Указывает человеку на клип, переход, маркер, ключ, слова, отрезок времени или часть клипа: окно подсвечивает их и \
             подписывает именем программы, а выбирает и открывает сам человек, кнопкой Show. Выбранного и открытого не меняет.",
            input_schema::<PointAt>(),
            &[
                &place,
                &[
                    reasons::WINDOW_OTHER_VARIANT,
                    reasons::WINDOW_OTHER_MONTAGE,
                    reasons::WINDOW_CANNOT_POINT,
                    language::OBJECT_WRONG_KIND,
                    language::CLIP_NOT_FOUND,
                    language::TRANSITION_NOT_FOUND,
                    language::MARKER_NOT_FOUND,
                    language::EFFECT_NOT_FOUND,
                    language::MASK_NOT_FOUND,
                    language::PIN_NOT_FOUND,
                    language::ZONE_NOT_FOUND,
                    language::FORCE_NOT_FOUND,
                    language::TRACKED_OBJECT_NOT_FOUND,
                    language::KEY_NOT_FOUND,
                    language::RANGE_EMPTY,
                    language::VALUE_OUT_OF_RANGE,
                    reasons::SPEECH_NOT_HEARD,
                    reasons::SPEECH_NO_WORDS,
                ],
            ],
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
            input_schema::<SeenWindow>(),
            &[&of_player[..3]],
        ),
        action(
            SEEK,
            "Ставит плейхед на время и останавливает показ. Время стыка, ключа, маркера или слова узнают чтениями.",
            input_schema::<PlayerSeek>(),
            &[&of_player],
        ),
        action(
            LISTEN,
            "Проигрывает монтаж без найденных пауз и запинок, не меняя его. Другая просьба к показу возвращает документ; \
             пустая `player.play` пробы не прерывает.",
            input_schema::<SeenWindow>(),
            &[
                &of_player[..3],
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

/// У каждой просьбы есть одна общая причина отказа: человек уже открыл другое место.
fn action(id: &str, summary: &str, input: Value, refusals: &[&[&str]]) -> Capability {
    let refusals = refusals.iter().copied().flatten();
    let refusals = [&reasons::WINDOW_MOVED].into_iter().chain(refusals);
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
