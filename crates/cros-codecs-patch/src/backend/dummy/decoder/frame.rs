// Copyright 2022 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! NV12-кадр для harness: CPU-плоскости у fake, отдельная VA surface у hardware tests.

use crate::decoder::StreamInfo;
use crate::video_frame::{ReadMapping, VideoFrame, WriteMapping};
use crate::{Fourcc, Resolution};
use std::cell::RefCell;

#[derive(Debug)]
pub struct TestFrame {
    coded: Resolution,
    display: Resolution,
    planes: [Vec<u8>; 2],
}

impl TestFrame {
    pub(crate) fn new(stream_info: &StreamInfo) -> Self {
        let coded = stream_info.coded_resolution;
        let pitch = (coded.width as usize + 1) & !1;
        Self {
            coded,
            display: stream_info.display_resolution,
            planes: [
                vec![0; pitch * coded.height as usize],
                vec![0; pitch * (coded.height as usize).div_ceil(2)],
            ],
        }
    }

    pub(crate) fn coded_resolution(&self) -> Resolution {
        self.coded
    }
    pub(crate) fn display_resolution(&self) -> Resolution {
        self.display
    }
}

struct FrameReadMapping<'a>(&'a [Vec<u8>; 2]);
impl<'a> ReadMapping<'a> for FrameReadMapping<'a> {
    fn get(&self) -> Vec<&[u8]> {
        self.0.iter().map(Vec::as_slice).collect()
    }
}
struct FrameWriteMapping<'a>(RefCell<Option<[&'a mut [u8]; 2]>>);
impl<'a> WriteMapping<'a> for FrameWriteMapping<'a> {
    fn get(&self) -> Vec<RefCell<&'a mut [u8]>> {
        // Каждый mutable mapping выдаёт свои плоскости только один раз.
        self.0
            .borrow_mut()
            .take()
            .expect("mutable frame mapping already consumed")
            .into_iter()
            .map(RefCell::new)
            .collect()
    }
}

impl VideoFrame for TestFrame {
    #[cfg(feature = "vaapi")]
    type MemDescriptor = ();
    #[cfg(feature = "vaapi")]
    type NativeHandle = libva::Surface<()>;
    #[cfg(feature = "v4l2")]
    type NativeHandle = v4l2r::memory::MmapHandle;

    fn fourcc(&self) -> Fourcc {
        Fourcc::from(b"NV12")
    }
    fn resolution(&self) -> Resolution {
        self.display
    }
    fn get_plane_size(&self) -> Vec<usize> {
        self.planes.iter().map(Vec::len).collect()
    }
    fn get_plane_pitch(&self) -> Vec<usize> {
        vec![(self.coded.width as usize + 1) & !1; 2]
    }
    fn map<'a>(&'a self) -> Result<Box<dyn ReadMapping<'a> + 'a>, String> {
        Ok(Box::new(FrameReadMapping(&self.planes)))
    }
    fn map_mut<'a>(&'a mut self) -> Result<Box<dyn WriteMapping<'a> + 'a>, String> {
        let [y, uv] = &mut self.planes;
        Ok(Box::new(FrameWriteMapping(RefCell::new(Some([y.as_mut_slice(), uv.as_mut_slice()])))))
    }

    #[cfg(feature = "vaapi")]
    fn to_native_handle(
        &self,
        display: &std::rc::Rc<libva::Display>,
    ) -> Result<Self::NativeHandle, String> {
        // VA backend удерживает эту surface до завершения picture. CRC читает native
        // decoded surface через nv12_image(), а не фиктивные CPU-плоскости.
        display
            .create_surfaces(
                libva::VA_RT_FORMAT_YUV420,
                Some(libva::VA_FOURCC_NV12),
                self.coded.width,
                self.coded.height,
                None,
                vec![()],
            )
            .map_err(|error| error.to_string())?
            .pop()
            .ok_or_else(|| "VA allocator returned no surface".to_string())
    }

    #[cfg(feature = "v4l2")]
    fn fill_v4l2_plane(&self, _: usize, _: &mut v4l2r::bindings::v4l2_plane) {
        panic!("TestFrame supports dummy and VAAPI tests only");
    }
    #[cfg(feature = "v4l2")]
    fn process_dqbuf(
        &mut self,
        _: std::sync::Arc<v4l2r::device::Device>,
        _: &v4l2r::Format,
        _: &v4l2r::ioctl::V4l2Buffer,
    ) {
        panic!("TestFrame supports dummy and VAAPI tests only");
    }
}
