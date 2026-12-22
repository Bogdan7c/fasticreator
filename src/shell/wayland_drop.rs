//! Файлы, которые бросают в окно из файлового менеджера, на Wayland.
//!
//! winit 0.30 о таких файлах не сообщает, поэтому окно само слушает устройство обмена
//! `wl_data_device`. Слушатель работает на соединении окна, но со своей очередью: события
//! читает цикл winit, а мы забираем свои, когда он просыпается. Дальше файлы идут обычным
//! путём ввода egui, тем же, что и на X11.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use percent_encoding::percent_decode_str;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

/// Список адресов файлов. Этот вид данных отдают все файловые менеджеры.
const FILE_LIST: &str = "text/uri-list";
/// С третьей версии источник знает, что файлы скопируют, а не переместят.
const PROTOCOL_VERSIONS: std::ops::RangeInclusive<u32> = 3..=3;

/// Слушатель перетаскивания. Должен быть уничтожен раньше соединения окна.
pub(super) struct WaylandDrop {
    connection: Connection,
    queue: EventQueue<DropState>,
    state: DropState,
    dropped: Receiver<Vec<PathBuf>>,
}

/// Что изменилось с прошлого опроса.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct DropNews {
    /// Над окном держат файлы.
    pub hovering: bool,
    pub files: Vec<PathBuf>,
}

struct DropState {
    /// Виды данных предложений, про которые композитор уже рассказал.
    offers: HashMap<ObjectId, Vec<String>>,
    /// Файлы, которые сейчас держат над окном.
    hovering: Option<WlDataOffer>,
    /// Прочитанные списки файлов приходят из потоков чтения.
    deliver: Sender<Vec<PathBuf>>,
    /// Будит окно, когда список прочитан.
    wake: Arc<dyn Fn() + Send + Sync>,
    // Устройство живёт, пока живёт слушатель.
    _device: WlDataDevice,
}

impl WaylandDrop {
    /// Подключается к соединению окна. `None` — окно не на Wayland либо композитор
    /// не умеет обмен данными: перетаскивания просто не будет.
    pub(super) fn listen(window: &Window, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: указатель принадлежит живому соединению winit. Слушатель хранится рядом
        // с окном и уничтожается до выхода из цикла событий, то есть раньше соединения.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        match Self::connect(Connection::from_backend(backend), wake) {
            Ok(listener) => Some(listener),
            Err(error) => {
                eprintln!("Перетаскивание файлов в окно недоступно: {error:#}");
                None
            }
        }
    }

    fn connect(connection: Connection, wake: Arc<dyn Fn() + Send + Sync>) -> anyhow::Result<Self> {
        let (globals, queue) = registry_queue_init::<DropState>(&connection)?;
        let handle = queue.handle();
        let manager: WlDataDeviceManager = globals.bind(&handle, PROTOCOL_VERSIONS, ())?;
        let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
        let (deliver, dropped) = channel();
        let state = DropState {
            offers: HashMap::new(),
            hovering: None,
            deliver,
            wake,
            _device: manager.get_data_device(&seat, &handle, ()),
        };
        connection.flush()?;
        Ok(Self {
            connection,
            queue,
            state,
            dropped,
        })
    }

    /// Разбирает накопленные события. Сокет читает цикл окна, поэтому ждать здесь нечего.
    pub(super) fn poll(&mut self) -> anyhow::Result<DropNews> {
        self.queue.dispatch_pending(&mut self.state)?;
        self.connection.flush()?;
        Ok(DropNews {
            hovering: self.state.hovering.is_some(),
            files: self.dropped.try_iter().flatten().collect(),
        })
    }
}

impl DropState {
    fn offers_files(&self, offer: &WlDataOffer) -> bool {
        self.offers
            .get(&offer.id())
            .is_some_and(|kinds| kinds.iter().any(|kind| kind == FILE_LIST))
    }

    fn forget(&mut self, offer: &WlDataOffer) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }

    /// Читает список файлов в своём потоке: его пишет другая программа и может не спешить.
    fn receive(&mut self, offer: WlDataOffer, connection: &Connection) {
        self.offers.remove(&offer.id());
        let (mut reader, writer) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                eprintln!("Не удалось принять брошенные файлы: {error}");
                offer.destroy();
                return;
            }
        };
        offer.receive(FILE_LIST.to_owned(), writer.as_fd());
        let deliver = self.deliver.clone();
        let wake = Arc::clone(&self.wake);
        let connection = connection.clone();
        // Наш конец трубы закрывается здесь же: иначе чтение не дождалось бы её конца.
        drop(writer);
        let read = move || {
            let mut list = String::new();
            match reader.read_to_string(&mut list) {
                Ok(_) => {
                    offer.finish();
                    // Окно могли закрыть, пока файлы читались.
                    let _ = deliver.send(files_of(&list));
                }
                Err(error) => eprintln!("Не удалось прочитать список брошенных файлов: {error}"),
            }
            offer.destroy();
            if let Err(error) = connection.flush() {
                eprintln!("Не удалось завершить перетаскивание: {error}");
            }
            wake();
        };
        if let Err(error) = std::thread::Builder::new()
            .name("file-drop".to_owned())
            .spawn(read)
        {
            eprintln!("Не удалось принять брошенные файлы: {error}");
        }
    }
}

/// Пути из списка `text/uri-list`. Адреса не из файловой системы пропускаются.
fn files_of(list: &str) -> Vec<PathBuf> {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let after_scheme = line.strip_prefix("file://")?;
            // Перед путём может стоять имя машины: file://localhost/home/…
            let path = &after_scheme[after_scheme.find('/')?..];
            let bytes = percent_decode_str(path).collect::<Vec<u8>>();
            Some(PathBuf::from(OsString::from_vec(bytes)))
        })
        .collect()
}

/// Брошенный файл для egui: путь известен, содержимое читает сам движок.
#[derive(Debug)]
pub(super) struct DroppedPath(pub PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

impl Dispatch<WlDataDevice, ()> for DropState {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        connection: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                if state.offers_files(&offer) {
                    offer.accept(serial, Some(FILE_LIST.to_owned()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                    state.hovering = Some(offer);
                } else {
                    // Отказ меняет курсор у источника: видно, что бросать сюда нечего.
                    offer.accept(serial, None);
                    state.forget(&offer);
                }
            }
            wl_data_device::Event::Drop => {
                if let Some(offer) = state.hovering.take() {
                    state.receive(offer, connection);
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(offer) = state.hovering.take() {
                    state.forget(&offer);
                }
            }
            // Буфер обмена обслуживает egui: здесь его предложения только занимали бы место.
            wl_data_device::Event::Selection { id: Some(offer) } => state.forget(&offer),
            _ => {}
        }
    }

    event_created_child!(DropState, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for DropState {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.offers.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for DropState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(DropState: ignore WlDataDeviceManager);
delegate_noop!(DropState: ignore WlSeat);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_addresses_become_paths() {
        let list = "# от файлового менеджера\r\n\
             file:///home/user/%D0%BE%D1%82%D0%BF%D1%83%D1%81%D0%BA%20%231.mp4\r\n\
             file://localhost/tmp/a.wav\r\n\
             https://example.com/b.mp4\r\n\r\n";
        assert_eq!(
            files_of(list),
            [
                PathBuf::from("/home/user/отпуск #1.mp4"),
                PathBuf::from("/tmp/a.wav")
            ]
        );
    }
}
