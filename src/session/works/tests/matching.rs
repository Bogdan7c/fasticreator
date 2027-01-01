//! Подгонка цвета в общем ряду: что меряют, что выходит одной правкой и когда посчитанное никому уже не нужно.
use super::*;
use crate::{
    editor::color_match::{MATCH_NAME, Portrait, matching_correction},
    engine::cache_gate::CacheGates,
    model::{
        creative::EffectInstance,
        ids::ClipId,
        project::LinkPolicy,
        tracking::scene::{Scene, seconds},
    },
    session::{
        services::objects::{ObjectMeans, Objects, matching::MATCH},
        works::fake::{FakeShots, tones_of},
    },
};
use operations::wire::ids::Numbered as _;

const WARM: [[u8; 3]; 2] = [[70, 40, 25], [230, 190, 150]];
const COLD: [[u8; 3]; 2] = [[30, 40, 60], [150, 170, 200]];

/// Монтаж с одним роликом и тот, кто меряет его цвет.
struct Studio {
    bench: Bench,
    shots: FakeShots,
    clip: ClipId,
    title: ClipId,
}

impl Studio {
    fn new() -> Self {
        let shots = FakeShots::default();
        let bench = Bench::with(|tools| {
            let means = ObjectMeans::default().measured_by(fake::shots(&shots));
            tools.objects = Objects::new(means, &CacheGates::default());
        });
        let scene = Scene::new();
        let (clip, title) = (scene.clip, scene.title);
        bench.host.open(Opened::new(scene.project)).unwrap();
        Self {
            bench,
            shots,
            clip,
            title,
        }
    }

    fn shows(&self, painted: [[u8; 3]; 2]) {
        self.shots.state().painted = Some(painted);
    }

    fn effects(&self) -> Vec<EffectInstance> {
        let document = self.bench.document();
        let clip = document.clip(self.clip).unwrap();
        clip.effects().instances().to_vec()
    }

    /// Под этот образец, измеренный раньше.
    fn like(sample: [[u8; 3]; 2]) -> Value {
        let portrait = portrait(sample);
        let bands = portrait.bands().iter();
        let bands = bands.map(|band| json!({ "color": band.color, "spread": band.spread }));
        json!({ "from": "measured", "bands": bands.collect::<Vec<_>>() })
    }

    fn input(&self, sample: &Value) -> Value {
        json!({ "clip": self.clip.name(), "at": "1s", "sample": sample })
    }

    fn orders(&self, sample: &Value) -> JobId {
        let input = self.input(sample);
        self.bench.orders(self.bench.owner, MATCH, input)
    }

    fn done(&self, job: JobId) -> Value {
        match self.bench.ended(job) {
            JobState::Done { result } => result.unwrap(),
            other => panic!("ждали конца: {other:?}"),
        }
    }

    /// Ждёт, пока службу спросят о плане.
    fn until_measured(&self, count: usize) {
        let deadline = Instant::now() + PATIENCE;
        while self.shots.state().asked.len() < count {
            assert!(Instant::now() < deadline, "план так и не меряют");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn portrait(painted: [[u8; 3]; 2]) -> Portrait {
    Portrait::of(&tones_of(painted)).unwrap()
}

/// Программа без окна: подогнала один клип под другой план, а итог годится образцом и дальше. Всё это — обычная коррекция одной правкой, а вторая подгонка меняет её же.
#[test]
fn a_program_matches_a_clip_and_reuses_the_sample() {
    let studio = Studio::new();
    studio.shows(COLD);
    let own = json!({ "from": "shot", "clip": studio.clip.name(), "at": "3s" });
    let told = studio.done(studio.orders(&own));
    let made = studio.effects();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title(), MATCH_NAME);
    assert_eq!(told["effect"], made[0].id().name());
    assert_eq!(told["lacking"], json!([]));
    let asked = studio.shots.state().asked.clone();
    let clip = studio.clip;
    assert_eq!(
        asked,
        [(clip, seconds(1.0), None), (clip, seconds(3.0), None)]
    );
    // Образец из итога — тот же самый, что измерен.
    let again = json!({ "from": "measured", "bands": told["sample"] });
    assert_eq!(again, Studio::like(COLD));

    studio.done(studio.orders(&Studio::like(WARM)));
    let changed = studio.effects();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].id(), made[0].id());
    let expected = matching_correction(&portrait(COLD), &portrait(WARM));
    assert_eq!(*changed[0].kind(), expected);
    let last = *studio.shots.state().asked.last().unwrap();
    assert_eq!(last, (clip, seconds(1.0), Some(made[0].id())));

    studio.bench.undoes();
    assert_eq!(studio.effects(), made, "одна отмена — одна подгонка");
    studio.bench.undoes();
    assert_eq!(studio.effects(), []);
}

/// Чужую громкость подгонка не замечает, а перемена самой картинки делает посчитанное ненужным.
#[test]
fn only_a_change_of_the_picture_spoils_the_match() {
    let studio = Studio::new();
    let job = studio.orders(&Studio::like(WARM));
    studio.until_measured(1);
    studio
        .bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    studio.shows(COLD);
    studio.done(job);
    assert_eq!(studio.effects().len(), 1);
    studio.bench.undoes();

    studio.shots.state().painted = None;
    let job = studio.orders(&Studio::like(WARM));
    studio.until_measured(2);
    studio.bench.person(EditorCommand::SetClipsEnabled {
        clips: vec![studio.clip],
        enabled: false,
        links: LinkPolicy::IgnoreLinks,
    });
    studio.shows(COLD);
    assert_eq!(studio.bench.ended(job), JobState::Outdated);
    assert_eq!(studio.effects(), []);
}

#[test]
fn a_stopped_match_leaves_nothing() {
    let studio = Studio::new();
    let job = studio.orders(&Studio::like(WARM));
    studio.until_measured(1);
    let session = studio.bench.host.session();
    session.cancel_job(studio.bench.owner, job).unwrap();
    assert_eq!(studio.bench.ended(job), JobState::Cancelled);
    studio.bench.quiet(MATCH);
    assert_eq!(studio.effects(), []);
}

/// Чего подогнать нельзя, о том говорят сразу и называют, что не так. Чёрный кадр узнают, только измерив.
#[test]
fn what_cannot_be_matched_is_refused_with_a_reason() {
    let studio = Studio::new();
    let good = Studio::like(WARM);
    let refused = |input: Value| {
        let refusal = studio.bench.acts(studio.bench.owner, MATCH, input);
        let refusal = refusal.unwrap_err();
        let words = [refusal.reason, refusal.field];
        words.map(|word| word.unwrap().into_string())
    };
    let with = |name: &str, value: Value| {
        let mut input = studio.input(&good);
        input[name] = value;
        input
    };
    let no_shot = |field: &str| [reasons::COLOR_NO_SHOT, field].map(str::to_owned);
    assert_eq!(
        refused(with("clip", json!(studio.title.name()))),
        no_shot("clip")
    );
    assert_eq!(refused(with("at", json!("1000s"))), no_shot("clip"));
    let late = json!({ "from": "shot", "clip": studio.clip.name(), "at": "1000s" });
    assert_eq!(refused(with("sample", late)), no_shot("sample.clip"));
    let mut few = good.clone();
    few["bands"].as_array_mut().unwrap().pop();
    let mut strange = good.clone();
    strange["bands"][0]["spread"] = json!(7.0);
    for bands in [few, strange] {
        let [reason, field] = refused(with("sample", bands));
        assert_eq!(reason, operations::reasons::VALUE_OUT_OF_RANGE);
        assert_eq!(field, "sample.bands");
    }

    studio.shows([[0; 3]; 2]);
    let job = studio.orders(&good);
    let JobState::Failed { refusal } = studio.bench.ended(job) else {
        panic!("чёрный кадр подогнан");
    };
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::COLOR_NOTHING_TO_MATCH)
    );
    assert_eq!(studio.effects(), []);
}
