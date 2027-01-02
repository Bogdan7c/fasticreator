//! Описание чтения окна и просьб к нему: имена, входы, права и причины отказа.
use kernel::reasons;
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, NoInput, Right, Value, input_schema,
    output_schema,
    window::{
        FindControls, FoundControls, PlayerPlay, PlayerSeek, PointAt, RecordVoice,
        VoiceRecordingState, WindowState,
    },
};

pub(super) const STATE: &str = "window.state";
pub(super) const POINT: &str = "window.point_at";
pub(super) const PLAY: &str = "player.play";
pub(super) const PAUSE: &str = "player.pause";
pub(super) const SEEK: &str = "player.seek";
pub(super) const RECORD: &str = "voice.record";
pub(super) const STOP_RECORDING: &str = "voice.stop";
pub(super) const VOICE: &str = "voice.recording";
pub(super) const CONTROLS: &str = "window.controls";

const ACTIONS: [&str; 6] = [POINT, PLAY, PAUSE, SEEK, RECORD, STOP_RECORDING];

pub(super) fn is_action(name: &str) -> bool {
    ACTIONS.contains(&name)
}

/// Показ меняется под рукой человека, поэтому такая просьба ждёт, пока он не закончит. Указать можно всегда: ничего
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
            POINT,
            "Указывает человеку на клип, переход, маркер, ключ, слова, отрезок времени, часть клипа, таблицу, управление самого окна или другое место: \
             окно подсвечивает их и подписывает именем программы, а выбирает и открывает сам человек, кнопкой Show. Выбранного \
             и открытого не меняет. Подсветка живёт и после ухода программы.",
            input_schema::<PointAt>(),
            &[
                &place,
                &[
                    reasons::WINDOW_MOVED,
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
                    language::TABLE_NOT_FOUND,
                    language::KEY_NOT_FOUND,
                    language::RANGE_EMPTY,
                    language::VALUE_OUT_OF_RANGE,
                    reasons::WINDOW_NO_CONTROL,
                    reasons::ACTION_UNKNOWN,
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
                    reasons::WINDOW_MOVED,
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
            &[&of_player[..3]],
        ),
        action(
            SEEK,
            "Ставит плейхед на время и останавливает показ. Время стыка, ключа, маркера или слова узнают чтениями.",
            input_schema::<PlayerSeek>(),
            &[&of_player, &[reasons::WINDOW_MOVED]],
        ),
        Capability {
            // Дубль ложится на монтаж сам, поэтому одного микрофона мало.
            rights: vec![Right::Microphone, Right::EditDirectly],
            ..action(
                RECORD,
                "Начинает запись голоса с места, где стоит плейхед: включает микрофон, отсчитывает три секунды и пускает монтаж. Человек видит отсчёт и подпись, кто её начал, и \
                 обрывает её в любой миг. Микрофон включается, только когда ваше имя побывало на экране: не побывало за voice.seen_within_seconds — window.hidden; \
                 драйвер этого не подтверждает — window.unconfirmed; имя не поместилось — voice.name_hidden. Дубль встаёт на монтаж одной правкой. Как идёт запись и чем кончилась, говорит voice.recording.",
                input_schema::<RecordVoice>(),
                &[&[
                    reasons::WINDOW_BUSY,
                    reasons::WINDOW_MOVED,
                    reasons::WINDOW_HIDDEN,
                    reasons::WINDOW_UNCONFIRMED,
                    reasons::VOICE_NAME_HIDDEN,
                    reasons::VOICE_NO_PLACE,
                ]],
            )
        },
        Capability {
            // Своё останавливают без прав, как и свою работу.
            rights: Vec::new(),
            ..action(
                STOP_RECORDING,
                "Заканчивает запись, которую вы же и начали: сказанное встаёт на монтаж, а во время отсчёта запись отменяется. Ответ приходит, когда микрофон закрыт; дубль встаёт со \
                 следующим кадром окна, и свёрнутое окно ставит его, когда вернётся. Записи нет — ничего не меняет. Начатую человеком или \
                 другой программой не трогает: window.busy.",
                input_schema::<NoInput>(),
                &[&[reasons::WINDOW_BUSY]],
            )
        },
    ]
}

pub(super) fn readings() -> Vec<Capability> {
    let voice = Capability {
        kind: CapabilityKind::Query,
        output: output_schema::<VoiceRecordingState>(),
        rights: vec![Right::ReadProject],
        ..action(
            VOICE,
            "Идёт ли запись голоса, слышно ли микрофон и чем кончилась прошлая запись в этом проекте. Самого звука здесь нет, только его громкость.",
            input_schema::<NoInput>(),
            &[],
        )
    };
    let state = Capability {
        kind: CapabilityKind::Query,
        output: output_schema::<WindowState>(),
        rights: vec![Right::ReadProject],
        ..action(
            STATE,
            "Что открыто, выбрано и играет в окне и чем занят человек. Окна чтение не будит. Без права read_content в ответе нет \
             ни слов речи, ни имён файлов. Место называют корнем любой ветки: окно открыто на своей.",
            input_schema::<NoInput>(),
            &[],
        )
    };
    let controls = Capability {
        kind: CapabilityKind::Query,
        output: output_schema::<FoundControls>(),
        rights: vec![Right::ReadProject],
        ..action(
            CONTROLS,
            "Где в окне делают это действие прямо сейчас: в какой панели и чем, а если управления не видно — почему и где оно бывает. Нужно, чтобы показать человеку дорогу, а не \
             чтобы править: править просят самим действием. Ответ берут с экрана, поэтому ждёт он следующего кадра окна.",
            input_schema::<FindControls>(),
            &[&[
                reasons::WINDOW_BUSY,
                reasons::WINDOW_MOVED,
                reasons::ACTION_UNKNOWN,
            ]],
        )
    };
    vec![state, voice, controls]
}

/// Общая причина отказа у всех одна: окно ещё не показало ни одного кадра.
fn action(id: &str, summary: &str, input: Value, refusals: &[&[&str]]) -> Capability {
    let refusals = refusals.iter().copied().flatten();
    let refusals = [&reasons::WINDOW_NOT_READY].into_iter().chain(refusals);
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Action,
        summary: summary.to_owned(),
        input,
        output: output_schema::<()>(),
        rights: vec![Right::ControlPlayback],
        // Окно у программы одно, и к одной ветке его не привязать.
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.map(|name| (*name).to_owned()).collect(),
    }
}
