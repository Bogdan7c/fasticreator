// Copyright 2023 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! This file contains a dummy backend whose only purpose is to let the decoder
//! run so we can test it in isolation.

use crate::backend::dummy::decoder::Backend;
use crate::backend::dummy::decoder::{Handle, TestFrame};

use crate::decoder::stateless::av1::Av1;
use crate::decoder::stateless::av1::StatelessAV1DecoderBackend;
use crate::decoder::stateless::NewStatelessDecoderError;
use crate::decoder::stateless::StatelessDecoder;
use crate::decoder::BlockingMode;

impl StatelessAV1DecoderBackend for Backend {
    fn change_stream_info(
        &mut self,
        stream_info: &crate::codec::av1::parser::StreamInfo,
    ) -> crate::decoder::stateless::StatelessBackendResult<()> {
        self.set_resolution(
            crate::Resolution::from((
                u32::from(stream_info.seq_header.max_frame_width_minus_1) + 1,
                u32::from(stream_info.seq_header.max_frame_height_minus_1) + 1,
            )),
            crate::Resolution::from((stream_info.render_width, stream_info.render_height)),
        );
        Ok(())
    }

    fn new_picture(
        &mut self,
        _: &crate::codec::av1::parser::FrameHeaderObu,
        timestamp: u64,
        alloc_cb: &mut dyn FnMut() -> Option<TestFrame>,
    ) -> crate::decoder::stateless::NewPictureResult<Self::Picture> {
        Handle::allocate(timestamp, alloc_cb)
    }

    fn begin_picture(
        &mut self,
        _: &mut Self::Picture,
        _: &crate::codec::av1::parser::StreamInfo,
        _: &crate::codec::av1::parser::FrameHeaderObu,
        _: &[Option<Self::Handle>; crate::codec::av1::parser::NUM_REF_FRAMES],
    ) -> crate::decoder::stateless::StatelessBackendResult<()> {
        Ok(())
    }

    fn decode_tile_group(
        &mut self,
        _: &mut Self::Picture,
        _: crate::codec::av1::parser::TileGroupObu,
    ) -> crate::decoder::stateless::StatelessBackendResult<()> {
        Ok(())
    }

    fn submit_picture(
        &mut self,
        picture: Self::Picture,
    ) -> crate::decoder::stateless::StatelessBackendResult<Self::Handle> {
        Ok(picture)
    }
}

impl StatelessDecoder<Av1, Backend> {
    // Creates a new instance of the decoder using the dummy backend.
    pub fn new_dummy(blocking_mode: BlockingMode) -> Result<Self, NewStatelessDecoderError> {
        Self::new(Backend::new(), blocking_mode)
    }
}
