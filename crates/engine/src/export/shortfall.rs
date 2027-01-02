//! Клипы, которые вышли в файл без того, о чём их просили: шум остался, детали не прибавлены, плавные кадры не нарисованы.
//!
//! Ролик из-за этого не бросают: так же эти клипы видны и в окне. Но и молчать нельзя, иначе человек узнает о них от зрителей.
use crate::{
    ahead::footage::{FootageKind, left_unimproved},
    helper_channel::Unimproved,
    model::{knowledge::Knowledge, media::MediaSource, project::Project, time::TimeRange},
    shelves::Shelves,
    solids::MontagePhysics,
};
use document::file_stamp::ContentMark;
use media_engine::{time::MediaRange, timeline::Timeline};

/// Каждый клип отрезка один раз, даже если его графика стоит в монтаже много раз.
pub(super) fn unimproved(
    project: &Project,
    (timeline, range): (&Timeline, MediaRange),
    shown: TimeRange,
    shelves: &Shelves,
) -> Vec<Unimproved> {
    let left = left_unimproved((timeline, range), shelves).into_iter();
    let named = left.map(|(clip, lacks)| {
        let mut clips = project.sequences().flat_map(|(_, montage)| montage.clips());
        let own = clips.find(|own| own.id().value() == clip);
        Unimproved {
            clip,
            name: own.map_or_else(|| format!("clip {clip}"), |own| own.name().to_owned()),
            lacks: lacks.into_iter().map(FootageKind::shelf).collect(),
            is_from_former_video: false,
        }
    });
    with_former_video(project, shown, named.collect())
}

/// Отмечает клипы, на которых что-то держится на прежнем видео.
fn with_former_video(
    project: &Project,
    range: TimeRange,
    mut told: Vec<Unimproved>,
) -> Vec<Unimproved> {
    for own in project.former_work_shown(range) {
        let clip = own.id().value();
        if let Some(known) = told.iter_mut().find(|own| own.clip == clip) {
            known.is_from_former_video = true;
            continue;
        }
        told.push(Unimproved {
            clip,
            name: own.name().to_owned(),
            lacks: Vec::new(),
            is_from_former_video: true,
        });
    }
    told
}

/// Тот же проект, где о каждом файле известно, что лежит в нём прямо сейчас. Экспорт верит диску, а не тому, что успело узнать окно: подменить файл могли за миг до него. Ходит
/// на диск, но только за видео, по которым что-то посчитано, и за картинками, по которым узнают форму падающего: с другой картинкой и падение другое.
pub(super) fn with_contents_seen_now(mut project: Project) -> Project {
    // И вложенные монтажи: падают в них так же, а снаружи о них ничего не сказано.
    let physics = MontagePhysics::everywhere(&project, &Knowledge::default());
    // План, который не собрать, не нарисовать и файлу: об этом экспорт скажет сам.
    let physics = physics.unwrap_or_default();
    let forms = physics.iter().flat_map(|own| own.sources(&project));
    let forms: Vec<_> = forms.map(MediaSource::id).collect();
    for source in project.sources_with_works().into_iter().chain(forms) {
        let file = project
            .media_source(source)
            .and_then(|own| own.asset_path());
        if let Some(now) = file.and_then(|file| ContentMark::at(file.as_ref())) {
            project.sees_content(source, now);
        }
    }
    project
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{EditorCommand, Rehearsal},
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            physics::{Physics, PhysicsRole},
            project::{ClipSpec, LinkPolicy, Place, Speed, TrackKind},
        },
        test_support::DirectEdits as _,
    };
    use crate::{
        model::{
            time::Time,
            tracking::scene::{Scene, seconds},
        },
        test_support::TempDir,
    };

    /// По картинке узнают форму падающего. Ни пути, ни вырезанного предмета на ней нет, но подменённую за миг до экспорта помощник всё равно замечает: упадёт она иначе. А картинку, которая просто стоит
    /// в кадре, он не перечитывает.
    #[test]
    fn a_falling_picture_replaced_right_before_the_export_is_noticed() {
        let folder = TempDir::new("export-former-picture");
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Video, "V1");
        let [falling, still] = [("falling.png", 0.0), ("still.png", 2.0)].map(|(name, from)| {
            let file = folder.file(name);
            std::fs::write(&file, b"first picture").unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new(name, streams, seconds(60.0));
            let source = source.with_path(file.to_str().unwrap()).into_still_image();
            let media = project.add_source(source).unwrap();
            project.sees_content(media, ContentMark::at(&file).unwrap());
            let range = TimeRange::new(seconds(from), seconds(from + 2.0)).unwrap();
            let clip = ClipSpec::media(name, media, range, Time::ZERO, Speed::NORMAL);
            let clip = if name == "falling.png" {
                clip.with_physics(Physics::new(PhysicsRole::Solid))
            } else {
                clip
            };
            project.add_clip(track, clip).unwrap();
            std::fs::write(&file, b"other picture").unwrap();
            media
        });
        let seen = with_contents_seen_now(project);
        let is_replaced = |media| seen.media_source(media).unwrap().replaced_by().is_some();
        assert!(is_replaced(falling));
        assert!(!is_replaced(still));
    }

    /// Падают внутри графики, а открыт монтаж, где она просто лежит: он ролику и нужен. Подменённую картинку замечают и там, на любой глубине.
    #[test]
    fn a_picture_falling_inside_a_nested_montage_is_noticed_too() {
        let folder = TempDir::new("export-former-nested");
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Video, "V1");
        let file = folder.file("falling.png");
        std::fs::write(&file, b"first picture").unwrap();
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new("falling", streams, seconds(60.0));
        let source = source.with_path(file.to_str().unwrap()).into_still_image();
        let media = project.add_source(source).unwrap();
        project.sees_content(media, ContentMark::at(&file).unwrap());
        let range = TimeRange::new(seconds(0.0), seconds(2.0)).unwrap();
        let clip = ClipSpec::media("falling", media, range, Time::ZERO, Speed::NORMAL);
        let clip = clip.with_physics(Physics::new(PhysicsRole::Solid));
        let mut inner = project.add_clip(track, clip).unwrap();
        std::fs::write(&file, b"other picture").unwrap();
        for depth in 1..=2 {
            let links = LinkPolicy::IgnoreLinks;
            let folded = project.fold_into_compound(&[inner], links);
            inner = folded.unwrap().clips[0];
            assert!(MontagePhysics::of_document(&project).is_none());
            let seen = with_contents_seen_now(project.clone());
            let is_replaced = seen.media_source(media).unwrap().replaced_by().is_some();
            assert!(is_replaced, "глубина {depth}");
        }
    }

    /// Видео подменили за миг до экспорта, и окно об этом ещё не узнало: помощник видит это сам. Говорит он только о клипах, которые за предметом едут.
    #[test]
    fn a_video_replaced_right_before_the_export_is_noticed() {
        let folder = TempDir::new("export-former-video");
        let file = folder.file("car.mp4");
        let mut scene = Scene::new();
        let whole = TimeRange::new(Time::ZERO, seconds(10.0)).unwrap();
        let told = |project: &Project| {
            let seen = with_contents_seen_now(project.clone());
            with_former_video(&seen, whole, Vec::new())
        };
        std::fs::write(&file, b"first film").unwrap();
        scene.follow_from(0.0, |_| ());
        let relink = EditorCommand::RelinkMediaSource {
            media: scene.media,
            path: file.to_str().unwrap().to_owned(),
        };
        let known = Knowledge::default();
        let moved = Rehearsal::of(&scene.project, Place::MAIN, [relink], &known);
        scene.project = moved.into_document();
        scene
            .project
            .sees_content(scene.media, ContentMark::at(&file).unwrap());
        assert!(told(&scene.project).is_empty());
        std::fs::write(&file, b"other film").unwrap();
        let clips = told(&scene.project);
        let named: Vec<_> = clips.iter().map(|own| own.clip).collect();
        assert_eq!(named, [scene.title.value()]);
        assert!(clips[0].is_from_former_video && clips[0].lacks.is_empty());
    }
}
