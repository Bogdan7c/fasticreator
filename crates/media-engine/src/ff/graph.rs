//! Граф фильтров FFmpeg. Параметры задаются по именам, а не строкой описания:
//! текст титра или путь с двоеточием не нужно экранировать.
use super::hardware::GpuDevice;
use crate::error::{EngineError, Result};
use ffmpeg_next::{Error, Rational, ffi::*, frame};
use std::{ffi::CString, ptr};

/// Узел графа. Указателем владеет сам граф, поэтому узел живёт не дольше него.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node(*mut AVFilterContext);

/// Что именно вернул выход графа.
pub(crate) enum Pulled<T> {
    Frame(T),
    /// Графу нужны ещё входные кадры.
    NeedsInput,
    Finished,
}

pub(crate) struct FilterGraph {
    raw: *mut AVFilterGraph,
    /// Последний добавленный номер: имена узлов обязаны различаться.
    next_name: usize,
}

// SAFETY: граф и его узлы используются только через `&mut self` владельца;
// FFmpeg не привязывает их к потоку, который их создал.
unsafe impl Send for FilterGraph {}

fn c_string(filter: &str, value: &str) -> Result<CString> {
    CString::new(value).map_err(|_| EngineError::filter(filter, "нулевой символ внутри параметра"))
}

fn check(filter: &str, status: i32) -> Result<()> {
    if status < 0 {
        return Err(EngineError::filter(filter, Error::from(status)));
    }
    Ok(())
}

impl FilterGraph {
    pub(crate) fn new() -> Result<Self> {
        super::ensure_initialized()?;
        // SAFETY: функция возвращает новый граф либо ноль.
        let raw = unsafe { avfilter_graph_alloc() };
        if raw.is_null() {
            return Err(EngineError::filter("graph", "не хватило памяти"));
        }
        Ok(Self { raw, next_name: 0 })
    }

    fn allocate(&mut self, filter: &str) -> Result<Node> {
        let name = c_string(filter, filter)?;
        let instance = c_string(filter, &format!("{filter}_{}", self.next_name))?;
        self.next_name += 1;
        // SAFETY: строки живы на время вызова, граф действителен.
        let context = unsafe {
            let definition = avfilter_get_by_name(name.as_ptr());
            if definition.is_null() {
                return Err(EngineError::filter(
                    filter,
                    "фильтра нет в этой сборке FFmpeg",
                ));
            }
            avfilter_graph_alloc_filter(self.raw, definition, instance.as_ptr())
        };
        if context.is_null() {
            return Err(EngineError::filter(filter, "не хватило памяти"));
        }
        Ok(Node(context))
    }

    /// Добавляет фильтр с параметрами «имя — значение».
    pub(crate) fn add(&mut self, filter: &str, options: &[(&str, String)]) -> Result<Node> {
        let node = self.allocate(filter)?;
        self.set_options(filter, node, options)?;
        Ok(node)
    }

    /// То же для фильтра, который работает на видеокарте.
    pub(crate) fn add_on_gpu(
        &mut self,
        filter: &str,
        options: &[(&str, String)],
        device: &GpuDevice,
    ) -> Result<Node> {
        let node = self.allocate(filter)?;
        // SAFETY: узел ещё не инициализирован; ссылкой дальше владеет libavfilter.
        unsafe { (*node.0).hw_device_ctx = device.new_reference()? };
        self.set_options(filter, node, options)?;
        Ok(node)
    }

    fn set_options(&mut self, filter: &str, node: Node, options: &[(&str, String)]) -> Result<()> {
        for (key, value) in options {
            let key_c = c_string(filter, key)?;
            let value_c = c_string(filter, value)?;
            // SAFETY: узел только что создан этим графом, строки живы на время вызова.
            let status = unsafe {
                av_opt_set(
                    node.0.cast(),
                    key_c.as_ptr(),
                    value_c.as_ptr(),
                    AV_OPT_SEARCH_CHILDREN as i32,
                )
            };
            check(&format!("{filter}: {key}={value}"), status)?;
        }
        // SAFETY: параметры уже заданы, строка инициализации не нужна.
        check(filter, unsafe { avfilter_init_str(node.0, ptr::null()) })
    }

    /// Вход графа под кадры такого же вида, как `sample`.
    pub(crate) fn add_video_input(
        &mut self,
        sample: &frame::Video,
        time_base: Rational,
        frame_rate: Rational,
    ) -> Result<Node> {
        let node = self.allocate("buffer")?;
        // SAFETY: кадр жив на время вызова; FFmpeg делает собственную ссылку на контекст
        // аппаратных кадров, а выделенную здесь структуру параметров освобождаем сами.
        unsafe {
            let source = sample.as_ptr();
            let parameters = av_buffersrc_parameters_alloc();
            if parameters.is_null() {
                return Err(EngineError::filter("buffer", "не хватило памяти"));
            }
            (*parameters).format = (*source).format;
            (*parameters).width = (*source).width;
            (*parameters).height = (*source).height;
            (*parameters).time_base = time_base.into();
            (*parameters).frame_rate = frame_rate.into();
            (*parameters).sample_aspect_ratio = AVRational { num: 1, den: 1 };
            (*parameters).hw_frames_ctx = (*source).hw_frames_ctx;
            (*parameters).color_space = (*source).colorspace;
            (*parameters).color_range = (*source).color_range;
            (*parameters).alpha_mode = (*source).alpha_mode;
            let status = av_buffersrc_parameters_set(node.0, parameters);
            av_free(parameters.cast());
            check("buffer", status)?;
            check("buffer", avfilter_init_str(node.0, ptr::null()))?;
        }
        Ok(node)
    }

    /// Вход графа под звук такого же вида, как `sample`.
    pub(crate) fn add_audio_input(&mut self, sample: &frame::Audio) -> Result<Node> {
        let node = self.allocate("abuffer")?;
        // SAFETY: см. `add_video_input`; раскладку каналов FFmpeg копирует.
        unsafe {
            let source = sample.as_ptr();
            let parameters = av_buffersrc_parameters_alloc();
            if parameters.is_null() {
                return Err(EngineError::filter("abuffer", "не хватило памяти"));
            }
            (*parameters).format = (*source).format;
            (*parameters).sample_rate = (*source).sample_rate;
            (*parameters).time_base = AVRational {
                num: 1,
                den: (*source).sample_rate,
            };
            let mut status =
                av_channel_layout_copy(&mut (*parameters).ch_layout, &(*source).ch_layout);
            if status >= 0 {
                status = av_buffersrc_parameters_set(node.0, parameters);
            }
            av_channel_layout_uninit(&mut (*parameters).ch_layout);
            av_free(parameters.cast());
            check("abuffer", status)?;
            check("abuffer", avfilter_init_str(node.0, ptr::null()))?;
        }
        Ok(node)
    }

    pub(crate) fn link(&mut self, from: Node, to: Node, input_pad: u32) -> Result<()> {
        self.link_pads(from, 0, to, input_pad)
    }

    pub(crate) fn link_pads(
        &mut self,
        from: Node,
        output_pad: u32,
        to: Node,
        input_pad: u32,
    ) -> Result<()> {
        // SAFETY: оба узла принадлежат этому графу; номера выводов FFmpeg проверяет сам.
        check("link", unsafe {
            avfilter_link(from.0, output_pad, to.0, input_pad)
        })
    }

    /// Проверяет граф и согласует форматы между узлами.
    pub(crate) fn configure(&mut self) -> Result<()> {
        // SAFETY: граф действителен, журнал не нужен.
        check("graph", unsafe {
            avfilter_graph_config(self.raw, ptr::null_mut())
        })
    }

    /// Описание кадров видеопамяти на выходе настроенного графа; ссылкой владеет получатель.
    /// Нужно кодеру: он открывается раньше, чем придёт первый кадр.
    pub(crate) fn output_hw_frames(&self, output: Node) -> Result<*mut AVBufferRef> {
        // SAFETY: узел принадлежит этому графу; функция возвращает заимствованную ссылку,
        // поэтому получателю создаётся собственная.
        unsafe {
            let borrowed = av_buffersink_get_hw_frames_ctx(output.0);
            let owned = if borrowed.is_null() {
                ptr::null_mut()
            } else {
                av_buffer_ref(borrowed)
            };
            if owned.is_null() {
                return Err(EngineError::filter("buffersink", "кадры не в видеопамяти"));
            }
            Ok(owned)
        }
    }

    /// Меняет параметр работающего фильтра без пересборки графа.
    pub(crate) fn command(&mut self, node: Node, command: &str, value: &str) -> Result<()> {
        let command_c = c_string(command, command)?;
        let value_c = c_string(command, value)?;
        // SAFETY: узел принадлежит этому графу; буфер ответа не нужен.
        let status = unsafe {
            avfilter_process_command(
                node.0,
                command_c.as_ptr(),
                value_c.as_ptr(),
                ptr::null_mut(),
                0, // длина буфера ответа
                0, // flags
            )
        };
        check(&format!("{command}={value}"), status)
    }

    /// Подаёт кадр; сам кадр остаётся у вызывающего и может быть подан снова.
    pub(crate) fn push(&mut self, input: Node, frame: &ffmpeg_next::Frame) -> Result<()> {
        // SAFETY: флаг KEEP_REF велит FFmpeg создать собственную ссылку на данные.
        check("buffer", unsafe {
            av_buffersrc_add_frame_flags(
                input.0,
                frame.as_ptr().cast_mut(),
                AV_BUFFERSRC_FLAG_KEEP_REF as i32,
            )
        })
    }

    /// Сообщает, что кадров больше не будет: фильтр отдаст накопленный хвост.
    pub(crate) fn finish_input(&mut self, input: Node) -> Result<()> {
        // SAFETY: нулевой кадр — документированный признак конца потока.
        check("buffer", unsafe {
            av_buffersrc_add_frame_flags(input.0, ptr::null_mut(), 0 /* flags */)
        })
    }

    pub(crate) fn pull_video(&mut self, output: Node) -> Result<Pulled<frame::Video>> {
        let mut pulled = frame::Video::empty();
        // SAFETY: выход принадлежит этому графу, кадр пуст и действителен.
        let status = unsafe { av_buffersink_get_frame(output.0, pulled.as_mut_ptr()) };
        Self::pulled(status, pulled)
    }

    pub(crate) fn pull_audio(&mut self, output: Node) -> Result<Pulled<frame::Audio>> {
        let mut pulled = frame::Audio::empty();
        // SAFETY: см. `pull_video`.
        let status = unsafe { av_buffersink_get_frame(output.0, pulled.as_mut_ptr()) };
        Self::pulled(status, pulled)
    }

    fn pulled<T>(status: i32, frame: T) -> Result<Pulled<T>> {
        if status == AVERROR(EAGAIN) {
            return Ok(Pulled::NeedsInput);
        }
        if status == AVERROR_EOF {
            return Ok(Pulled::Finished);
        }
        check("buffersink", status)?;
        Ok(Pulled::Frame(frame))
    }
}

impl Drop for FilterGraph {
    fn drop(&mut self) {
        // SAFETY: граф освобождается ровно один раз вместе со всеми узлами.
        unsafe { avfilter_graph_free(&mut self.raw) }
    }
}
