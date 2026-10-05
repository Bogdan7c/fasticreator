// Copyright 2022 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Тестовый backend: сохраняет выделенный кадр и его метаданные, но не декодирует пиксели.

use std::sync::Arc;

use crate::decoder::stateless::{
    NewPictureError, NewPictureResult, StatelessCodec, StatelessDecoderBackend,
    StatelessDecoderBackendPicture,
};
use crate::decoder::{DecodedHandle, StreamInfo};
use crate::{DecodedFormat, Resolution};

mod frame;
pub(crate) use frame::TestFrame;

/// Picture и выходной handle удерживают один кадр, в том числе для двух полей H.264.
#[derive(Clone)]
pub struct Handle {
    frame: Arc<TestFrame>,
    timestamp: u64,
}

impl Handle {
    pub(crate) fn allocate(
        timestamp: u64,
        alloc_cb: &mut dyn FnMut() -> Option<TestFrame>,
    ) -> NewPictureResult<Self> {
        let frame = alloc_cb().ok_or(NewPictureError::OutOfOutputBuffers)?;
        Ok(Self { frame: Arc::new(frame), timestamp })
    }

    pub(crate) fn second_field(&self, timestamp: u64) -> Self {
        Self { frame: Arc::clone(&self.frame), timestamp }
    }
}

impl DecodedHandle for Handle {
    type Frame = TestFrame;

    fn video_frame(&self) -> Arc<Self::Frame> {
        Arc::clone(&self.frame)
    }
    fn coded_resolution(&self) -> Resolution {
        self.frame.coded_resolution()
    }
    fn display_resolution(&self) -> Resolution {
        self.frame.display_resolution()
    }
    fn timestamp(&self) -> u64 {
        self.timestamp
    }
    fn sync(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn is_ready(&self) -> bool {
        true
    }
}

/// StreamInfo принадлежит backend; reset не освобождает кадры, принадлежащие handles.
pub struct Backend {
    stream_info: StreamInfo,
}

impl Backend {
    pub(crate) fn new() -> Self {
        Self {
            stream_info: StreamInfo {
                format: DecodedFormat::NV12,
                min_num_frames: 4,
                coded_resolution: Resolution::from((320, 200)),
                display_resolution: Resolution::from((320, 200)),
            },
        }
    }

    pub(crate) fn set_resolution(&mut self, coded: Resolution, display: Resolution) {
        self.stream_info.coded_resolution = coded;
        self.stream_info.display_resolution = display;
    }
}

impl<Codec: StatelessCodec> StatelessDecoderBackendPicture<Codec> for Backend {
    type Picture = Handle;
}

impl StatelessDecoderBackend for Backend {
    type Handle = Handle;

    fn stream_info(&self) -> Option<&StreamInfo> {
        Some(&self.stream_info)
    }

    fn reset_backend(&mut self) -> anyhow::Result<()> {
        // У dummy нет очереди аппаратных заданий; параметры потока сохраняются.
        Ok(())
    }
}

#[cfg(test)]
mod tests;
