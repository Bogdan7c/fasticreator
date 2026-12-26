//! Строгая проверка Vulkan. Голый Vulkan не ловит ошибки программы сам: неверный барьер может
//! испортить картинку или повесить видеокарту. Слой проверки находит такие ошибки заранее.
use ash::vk;
use std::{
    ffi::{CStr, c_void},
    sync::{Arc, Mutex, PoisonError},
};

pub(crate) const LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// Включать ли слой проверки. Он замедляет работу в разы, поэтому обычный запуск идёт без него.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Validation {
    #[default]
    Off,
    /// Проверять вызовы и порядок доступа к памяти. Без установленного слоя — ошибка запуска.
    Strict,
}

impl Validation {
    /// Имя переменной окружения для ручной проверки: `FASTICREATOR_GPU_CHECK=1`.
    pub const VARIABLE: &str = "FASTICREATOR_GPU_CHECK";

    pub fn from_environment() -> Self {
        match std::env::var_os(Self::VARIABLE) {
            Some(value) if !value.is_empty() && value != "0" => Self::Strict,
            _ => Self::Off,
        }
    }
}

/// Найденные нарушения. Драйвер пишет сюда из любого потока.
#[derive(Clone, Default)]
pub(crate) struct Complaints(Arc<Mutex<Vec<String>>>);

impl Complaints {
    pub(crate) fn add(&self, text: String) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text);
    }

    pub(crate) fn list(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Описание приёмника сообщений. Возвращённая структура хранит адрес `self`,
    /// поэтому `self` обязан жить не меньше экземпляра Vulkan.
    pub(crate) fn messenger_info(
        self: &Arc<Self>,
    ) -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
        vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                    | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
            )
            .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
            .pfn_user_callback(Some(on_message))
            .user_data(Arc::as_ptr(self).cast_mut().cast())
    }
}

/// Вызывается драйвером. Паниковать здесь нельзя: выше по стеку чужой код.
unsafe extern "system" fn on_message(
    _severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _kinds: vk::DebugUtilsMessageTypeFlagsEXT,
    message: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    complaints: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: слой передаёт живое описание на время вызова, а адрес приёмника задан в
    // `messenger_info` и живёт дольше экземпляра Vulkan.
    let (message, complaints) =
        unsafe { (message.as_ref(), complaints.cast::<Complaints>().as_ref()) };
    if let (Some(message), Some(complaints)) = (message, complaints)
        && !message.p_message.is_null()
    {
        // SAFETY: текст сообщения — строка с нулём на конце, живая на время вызова.
        let text = unsafe { CStr::from_ptr(message.p_message) }.to_string_lossy();
        eprintln!("Vulkan: {text}");
        complaints.add(text.into_owned());
    }
    vk::FALSE
}
