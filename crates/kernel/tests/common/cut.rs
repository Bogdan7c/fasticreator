//! Часы, которые перед назначенным входом под замок делают чужое дело. Так сосед вмешивается ровно между двумя шагами, и
//! потоки для этого не нужны.
use super::desk::Desk;
use document::model::project::Project;
use kernel::*;
use std::sync::{Arc, Mutex};

type Deed = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub struct Cut(Mutex<Option<(u32, Deed)>>);

impl Cut {
    /// Перед таким по счёту входом, начиная с этого места, сосед успеет сделать своё.
    pub fn before_entry(&self, entry: u32, deed: impl FnOnce() + Send + 'static) {
        *self.0.lock().unwrap() = Some((entry, Box::new(deed)));
    }

    /// Успел ли сосед. Если нет, до назначенного входа дело не дошло, и сосед уже не вмешается.
    pub fn has_happened(&self) -> bool {
        self.0.lock().unwrap().take().is_none()
    }
}

impl Clock for Cut {
    fn now(&self) -> Now {
        let mut planned = self.0.lock().unwrap();
        let deed = match planned.take() {
            Some((1, deed)) => Some(deed),
            Some((entry, deed)) => {
                *planned = Some((entry - 1, deed));
                None
            }
            None => None,
        };
        // Сосед и сам смотрит на часы.
        drop(planned);
        if let Some(deed) = deed {
            deed();
        }
        super::at(0)
    }
}

/// Стол, на котором часы вмешиваются.
pub fn desk_with_cuts(
    document: Project,
    settings: Settings,
    ports: impl FnOnce(Ports) -> Ports,
) -> (Desk, Arc<Cut>) {
    let cut = Arc::new(Cut::default());
    let clock = Arc::clone(&cut);
    let desk = Desk::on(document, settings, |own| ports(Ports { clock, ..own }));
    (desk, cut)
}
