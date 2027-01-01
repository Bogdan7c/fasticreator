//! Файл переписали под прежним именем: проект узнаёт об этом сам, и ничего посчитанного по прежнему под новым не остаётся.
use super::{hearing::shown_wave, *};
use crate::test_support::tone;
use crate::{
    model::{
        media::{MediaContentKey, MediaSource},
        time::TICKS_PER_SECOND,
    },
    session::{
        services::media::{
            fake::FakeVoices,
            pages::followed::Whereabouts,
            renew::{LengthIs, RENEW, Renewal},
        },
        works::{fake::spoken_film_from, tools::examine_files},
    },
};
use document::file_stamp::ContentMark;
use std::path::PathBuf;

/// Монтаж из одного файла: клип берёт первые двенадцать секунд.
struct Stand {
    bench: Bench,
    _folder: TempDir,
    file: PathBuf,
}

impl Stand {
    fn new(name: &str) -> Self {
        Self::with(name, |_| ())
    }

    fn with(name: &str, change: impl FnOnce(&mut Tools)) -> Self {
        let folder = TempDir::new(name);
        let file = folder.file("voice.wav");
        std::fs::write(&file, tone(12.0, 0.8)).unwrap();
        let bench = Bench::with(|tools| {
            tools.examine = examine_files(Time::from_ticks(1));
            change(tools);
        });
        let (film, ..) = spoken_film_from(&file);
        bench.host.open(Opened::new(film)).unwrap();
        let stand = Self {
            bench,
            _folder: folder,
            file,
        };
        stand.is_watched();
        stand
    }

    /// Ждёт, пока на файл посмотрят впервые: таким его и прочитали.
    fn is_watched(&self) {
        let pages = self.bench.engine.pages();
        self.bench.until_so("первого взгляда", || {
            matches!(pages.whereabouts(&self.file), Whereabouts::At(_))
        });
        self.bench.rests();
    }

    /// Подменяет файл целиком, как делает большинство программ: недописанного никто не застанет, сколько бы машина ни медлила.
    fn writes(&self, content: &[u8]) {
        let fresh = self.file.with_extension("fresh");
        std::fs::write(&fresh, content).unwrap();
        std::fs::rename(&fresh, &self.file).unwrap();
    }

    fn source(&self) -> MediaSource {
        self.bench.document().media_sources()[0].clone()
    }

    fn content(&self) -> MediaContentKey {
        self.source().content_key()
    }

    /// Ждёт следующей перемены и возвращает рассказ о ней.
    fn renewed_since(&self, before: MediaContentKey) -> Renewal {
        self.bench
            .until_so("нового файла", || self.content() != before);
        self.last_told()
    }

    /// Знает ли проект, что за содержимое сейчас лежит в файле.
    fn knows_the_content(&self) -> bool {
        let mark = ContentMark::at(&self.file);
        mark.is_some() && self.source().content_mark() == mark
    }

    fn last_told(&self) -> Renewal {
        let jobs = self.bench.jobs_of(RENEW);
        let last = jobs.iter().max_by_key(|job| job.id).unwrap();
        let JobState::Done { result } = self.bench.ended(last.id) else {
            panic!("не перечитали: {:?}", self.bench.job(last.id).state);
        };
        Renewal::told(&result.unwrap()).unwrap()
    }
}

/// Переэкспортировали звук, пока проект открыт: волна и длина уже о новом, клип на месте, а человеку есть что сказать. Отменять тут нечего, и до рук человека `Ctrl+Z` доходит мимо.
#[test]
fn a_rewritten_file_is_known_without_asking() {
    let stand = Stand::new("renew-wave");
    let bench = &stand.bench;
    let (before, first) = (bench.document(), stand.content());
    let loud = shown_wave(bench, first);
    bench.turns_down();
    stand.writes(&tone(3.0, 0.1));
    let told = stand.renewed_since(first);
    assert_eq!(told.media(), Some(bench.media));
    assert_eq!(told.version, stand.content().revision().value());
    assert_eq!((told.length_before, told.length), (Some(12.0), Some(3.0)));
    assert_eq!(
        (told.length_is, told.clips_past_end),
        (LengthIs::Shorter, 1)
    );
    assert_eq!((told.lost.len(), told.problem), (0, None));
    assert!(stand.knows_the_content());
    let quiet = shown_wave(bench, stand.content());
    assert!(loud > 0.5 && quiet < 0.2, "{loud} и {quiet}");
    let clips = |own: &Project| own.clips_everywhere().cloned().collect::<Vec<_>>();
    assert_eq!(clips(&bench.document()), clips(&before));
    let renewed = stand.content();
    bench.undoes();
    assert_eq!(bench.master(), 0.0);
    assert!(bench.document() == before, "отменили не только громкость");
    assert_eq!(stand.content(), renewed, "отмена вернула прежний файл");
    assert!(!bench.host.session().view(bench.owner).unwrap().can_undo);
    // Файл больше не трогают — и его больше не читают.
    bench.rests();
    assert_eq!(bench.jobs_of(RENEW).len(), 1);
    // Вернули прежнюю длину: прежней теперь зовётся та, что была в файле, а не та, которую держат клипы.
    stand.writes(&tone(12.0, 0.8));
    let told = stand.renewed_since(renewed);
    assert_eq!((told.length_before, told.length), (Some(3.0), Some(12.0)));
    assert_eq!((told.length_is, told.clips_past_end), (LengthIs::Longer, 0));
}

/// Многие программы сначала убирают прежний файл, а новый кладут через миг. Пока его нет, никто ничего не делает, а вернулся — читают, даже если с виду он тот же.
#[test]
fn a_file_may_be_away_for_a_moment() {
    let stand = Stand::new("renew-away");
    let first = stand.content();
    let aside = stand.file.with_extension("aside");
    std::fs::rename(&stand.file, &aside).unwrap();
    // Не по часам: на занятой машине на файл могли ещё не взглянуть.
    let files = &stand.bench.engine.works.tools().media.memory.files;
    let is_missed = || files.misses(&stand.file);
    stand.bench.until_so("замеченной пропажи", is_missed);
    stand.bench.rests();
    assert!(stand.bench.jobs_of(RENEW).is_empty());
    assert_eq!(stand.content(), first);
    std::fs::rename(&aside, &stand.file).unwrap();
    let told = stand.renewed_since(first);
    assert_eq!((told.length_is, told.problem), (LengthIs::Same, None));
}

/// Программа пишет поверх прежнего и замирает на полпути. Недописанное могли успеть прочесть, но последним словом остаётся целый файл.
#[test]
fn a_file_written_with_a_pause_is_read_whole_in_the_end() {
    use std::io::Write as _;
    let stand = Stand::new("renew-slow");
    let whole = tone(3.0, 0.1);
    let (half, rest) = whole.split_at(whole.len() / 2);
    let first = stand.content();
    let mut file = std::fs::File::create(&stand.file).unwrap();
    file.write_all(half).unwrap();
    stand.renewed_since(first);
    file.write_all(rest).unwrap();
    drop(file);
    let is_whole = || {
        let jobs = stand.bench.jobs_of(RENEW).into_iter();
        // Чтение, посреди которого файл дописали, кончается отказом, и за ним идёт следующее.
        let last = jobs.max_by_key(|job| job.id).unwrap();
        let JobState::Done { result } = last.state else {
            return false;
        };
        let told = Renewal::told(&result.unwrap()).unwrap();
        told.length == Some(3.0) && told.problem.is_none()
    };
    stand.bench.until_so("целого файла", is_whole);
    let quiet = shown_wave(&stand.bench, stand.content());
    assert!(quiet < 0.2, "{quiet}");
}

/// Под прежним именем лежит мусор: прежнего там всё равно нет, и об этом сказано. Записали хороший — прочли его.
#[test]
fn a_spoiled_file_is_told_and_read_again_when_it_is_whole() {
    let stand = Stand::new("renew-spoiled");
    let described = stand.source();
    stand.writes(b"not a sound");
    let told = stand.renewed_since(described.content_key());
    assert_eq!(
        told.problem.as_deref(),
        Some(reasons::MEDIA_FILE_UNREADABLE)
    );
    assert_eq!(stand.source(), described, "о новом ничего не известно");
    assert_eq!(stand.source().content_mark(), None);
    let spoiled = stand.content();
    stand.writes(&tone(20.0, 0.5));
    let told = stand.renewed_since(spoiled);
    assert_eq!((told.length, told.problem), (Some(20.0), None));
    assert!(stand.knows_the_content());
    assert_eq!(
        stand.source().duration(),
        Time::from_ticks(20 * TICKS_PER_SECOND)
    );
}

/// Файл у веток общий, а документы свои: о новом узнают все, и та, на которую никто не смотрит.
#[test]
fn every_variant_learns_about_it() {
    let stand = Stand::new("renew-variants");
    let bench = &stand.bench;
    let input = json!({ "name": "Try", "parent": 1 });
    let made = bench.acts(bench.owner, "variant.make", input).unwrap();
    let other = VariantId(made["id"].as_u64().unwrap());
    let content = |variant| {
        let project = bench.host.project_turn();
        let document = bench.host.frozen(project, variant).unwrap().document;
        document.media_sources()[0].content_key()
    };
    let before = content(other);
    stand.writes(&tone(5.0, 0.3));
    for variant in [VariantId::MAIN, other] {
        bench.until_so("обеих веток", || content(variant) != before);
    }
    bench.rests();
    assert_eq!(bench.jobs_of(RENEW).len(), 2);
}

/// Голос чистят заново: чистый звук прежнего файла под новым не играет.
#[test]
fn a_voice_is_cleaned_again() {
    let voices = FakeVoices::default();
    let cleaner = voices.cleaner();
    let stand = Stand::with("renew-voice", |tools| tools.media.cleaner = cleaner);
    let document = stand.bench.document();
    let clip = document.clips_everywhere().next().unwrap().id();
    stand.bench.person(EditorCommand::SetClipVoiceCare {
        clip,
        care: crate::model::sound_care::VoiceCare::default().with_cleaning(100.0),
    });
    let first = vec![(stand.file.clone(), 0)];
    stand
        .bench
        .until_so("первой очистки", || voices.asked() == first);
    stand.writes(&tone(12.0, 0.2));
    stand
        .bench
        .until_so("второй очистки", || voices.asked().len() == 2);
}

/// Просит и программа: она знает, когда кончила писать, и ждать обхода ей незачем. Файла у источника нет — перечитывать нечего.
#[test]
fn a_program_may_ask_for_it() {
    let stand = Stand::new("renew-asked");
    let bench = &stand.bench;
    let first = stand.content();
    let input = json!({ "media": format!("media:{}", bench.media.value()) });
    let job = bench.orders(bench.owner, RENEW, input.clone());
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    assert_ne!(stand.content(), first);
    assert_eq!(stand.last_told().length_is, LengthIs::Same);
    let guest = bench.guest("helper", &[Right::EditDirectly]);
    let refused = bench.acts(guest, RENEW, input).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::ReadFiles));
}

/// Пропавший навсегда файл не читают, и просьба об этом говорит.
#[test]
fn a_lost_file_cannot_be_read() {
    let stand = Stand::new("renew-lost");
    let (bench, first) = (&stand.bench, stand.content());
    std::fs::remove_file(&stand.file).unwrap();
    let input = json!({ "media": format!("media:{}", bench.media.value()) });
    let job = bench.orders(bench.owner, RENEW, input);
    assert_eq!(why(&bench.ended(job)), reasons::MEDIA_FILE_MISSING);
    assert_eq!(stand.content(), first);
}

/// Потерянному нашли другой файл: длина у источника теперь его, а не потерянного. Отменили — вернулось всё сразу.
#[test]
fn a_found_file_brings_its_own_length() {
    let stand = Stand::new("renew-found");
    let bench = &stand.bench;
    let before = stand.source();
    let other = stand.file.with_file_name("other.wav");
    std::fs::write(&other, tone(20.0, 0.5)).unwrap();
    let input = bench.relink(other.to_str().unwrap());
    let job = bench.orders(bench.owner, relink::RELINK, input);
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    let length = || stand.source().duration();
    assert_eq!(length(), Time::from_ticks(20 * TICKS_PER_SECOND));
    assert_eq!(stand.source().content_mark(), ContentMark::at(&other));
    bench.undoes();
    assert_eq!(stand.source(), before);
    assert_eq!(stand.source().content_mark(), before.content_mark());
    assert_eq!(stand.content(), before.content_key());
}

/// Открыли другой проект с тем же файлом: он читал его уже таким, и помнить о прежних переменах ему незачем.
#[test]
fn another_project_starts_from_the_file_as_it_is() {
    let stand = Stand::new("renew-reopened");
    let bench = &stand.bench;
    let first = stand.content();
    stand.writes(&tone(3.0, 0.1));
    stand.renewed_since(first);
    let (film, ..) = spoken_film_from(&stand.file);
    bench.host.open(Opened::new(film)).unwrap();
    let opened = stand.content();
    for _ in 0..3 {
        bench.rests();
    }
    assert_eq!(stand.content(), opened);
}
