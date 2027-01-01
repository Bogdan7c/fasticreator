//! Кадр, который видит человек, и кадр, который получает чужая программа, — один и тот же до точки.
use super::*;
use crate::{
    engine::{
        format_trials::FormatTrials,
        ports::{LentCard, SharedFrame, WindowCard},
    },
    export::{ExportDesk, HelperProcess},
    model::{
        clip_style::ClipStyle,
        project::TrackKind,
        shape::{Shape, ShapeKind},
    },
    session::{ClientSettings, EnginePorts, ProgramPorts, project::ProjectActions},
    workspace::{SettingsHome, as_asked},
};
use kernel::{Arrival, DiskFiles, Host, Link, Opened, Rights, Standing};
use protocol::{
    ClientKind, ClientName, ConnectorId, Decision, Delivery, Grant, Greeting, Lease, Request,
    RequestId, Right, Scope, ServerMessage, VariantId,
};
use serde_json::json;

/// Повёрнутая полупрозрачная звезда и надпись над ней: файлов нет, поэтому рисует это любая видеокарта.
fn drawn() -> Project {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let below = project.add_track(TrackKind::Text, "T1");
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range);
    let star = project.add_clip(below, star).unwrap();
    let mut style = ClipStyle::default();
    style.opacity = 60.0;
    style.rotation = 20.0;
    project
        .set_clip_style(star, style, &Knowledge::default())
        .unwrap();
    let above = project.add_track(TrackKind::Text, "T2");
    let title = ClipSpec::text("Гость", "Гость", range);
    project.add_clip(above, title).unwrap();
    project
}

/// Клиент внутри программы: берёт кадр видеопамятью.
fn insider(host: &Host) -> Link {
    let connector = ConnectorId::new("panel").unwrap();
    let grant = Grant {
        right: Right::ReadFrames,
        decision: Decision::Allow,
        scope: Scope::default(),
    };
    host.load_rights(&connector, Rights::read(&DiskFiles, vec![grant]))
        .unwrap();
    let joined = host.session().connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("Panel").unwrap(),
            resume: None,
            deliveries: vec![Delivery::Shared],
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: vec![Delivery::Shared],
    });
    joined.unwrap().link
}

fn frame_for(host: &Host, link: Link, input: serde_json::Value) -> Lease {
    let request = Request::Acquire {
        resource: "project.frame".to_owned(),
        input,
        place: protocol::Place::root(VariantId(1)),
    };
    match host.session().handle(link, RequestId(1), request) {
        ServerMessage::Lease { lease, .. } => lease,
        other => panic!("ждали кадра: {other:?}"),
    }
}

#[test]
fn a_client_gets_the_very_frame_the_window_shows() {
    let project = drawn();
    let mut window = RealPlayback::new(project.clone());
    window.transport(Action::Seek(seconds(2.0)));
    let shown = window.wait_frame(|frame| frame.at == to_media_time(seconds(2.0)));
    let crate::media::FramePicture::Gpu(shown) = &shown.picture else {
        panic!("кадр обязан оставаться в видеопамяти");
    };

    let card = Arc::<LentCard>::default();
    let shelves = Shelves::within("/nonexistent");
    let trials = FormatTrials::within("/nonexistent".into(), "test card");
    let (own, neural) = crate::session::works::fake::card();
    let window = WindowCard {
        gpu: &own,
        neural: &neural,
        solids: None,
    };
    card.lend(Some(window), &shelves, &trials);
    let models = crate::session::works::fake::known_models();
    let card = as_asked(&SettingsHome::in_memory(), &models, card, || None);
    let card = Arc::new(card);
    let runner = HelperProcess::new(Arc::new(|| ()));
    let limits = ClientSettings::default();
    let desk = ExportDesk::alone(Box::new(runner), limits.exports_kept());
    let tools = crate::session::works::fake::tools(card, &desk);
    let engine = EnginePorts::new(
        tools,
        crate::session::works::fake::settings(),
        desk,
        &limits,
    );
    let actions = ProjectActions::new(
        Default::default(),
        Arc::<crate::session::project::Errands>::default(),
    );
    let host = crate::session::start(
        Opened::new(project),
        &limits,
        Default::default(),
        Arc::new(actions),
        &engine,
        ProgramPorts::default(),
    )
    .unwrap();
    let link = insider(&host);
    let size = json!({ "width": shown.width(), "height": shown.height() });
    let lease = frame_for(&host, link, json!({ "at": "2s", "within": size }));
    assert!(!lease.is_draft, "{lease:?}");
    let lent = host.session().resource(link, lease.id).unwrap();
    let lent = lent.downcast::<SharedFrame>().unwrap();
    let pixels = |texture| gpu().read_texture(texture).unwrap().bytes;
    let own = pixels(&lent.0.texture);
    assert!(
        own.iter().any(|byte| *byte > 100 && *byte < 255),
        "кадр пуст"
    );
    assert_eq!(own, pixels(shown));
}
