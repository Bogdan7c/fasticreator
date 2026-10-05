//! Функциональная приёмка harness: выходные кадры, CRC, format change, flush и отказы.

use std::collections::VecDeque;
use std::os::fd::BorrowedFd;
use std::sync::Arc;

use super::*;
use crate::backend::dummy::decoder::Handle;
use crate::decoder::{DecodedNv12Image, ReadyFramesQueue};
use crate::{DecodedFormat, Resolution};

/// Native readback у fake отличается от CPU backing: CRC обязан читать decoded surface.
struct OutputHandle {
    backing: Handle,
    native_image: Option<DecodedNv12Image>,
    fail_sync: bool,
}

impl DecodedHandle for OutputHandle {
    type Frame = TestFrame;
    fn video_frame(&self) -> Arc<TestFrame> {
        self.backing.video_frame()
    }
    fn coded_resolution(&self) -> Resolution {
        self.backing.coded_resolution()
    }
    fn display_resolution(&self) -> Resolution {
        self.backing.display_resolution()
    }
    fn timestamp(&self) -> u64 {
        self.backing.timestamp()
    }
    fn is_ready(&self) -> bool {
        !self.fail_sync
    }
    fn sync(&self) -> anyhow::Result<()> {
        if self.fail_sync {
            bail!("fake synchronization failure");
        }
        Ok(())
    }
    fn nv12_image(&self) -> anyhow::Result<Option<DecodedNv12Image>> {
        Ok(self.native_image.as_ref().map(|image| DecodedNv12Image {
            width: image.width,
            height: image.height,
            y_stride: image.y_stride,
            uv_stride: image.uv_stride,
            y_plane: image.y_plane.clone(),
            uv_plane: image.uv_plane.clone(),
        }))
    }
}

/// Первый packet расходуется по одному байту, второй кадр задерживается до flush.
struct RecordingDecoder {
    stream_info: StreamInfo,
    events: VecDeque<DecoderEvent<OutputHandle>>,
    delayed: Option<OutputHandle>,
    poll_signal: ReadyFramesQueue<OutputHandle>,
    consumed: Vec<(u64, Vec<u8>)>,
    allocation_resolutions: Vec<Resolution>,
    needs_format: bool,
    empty_control_transitions: usize,
    fail_decode: bool,
    fail_sync: bool,
    fail_flush: bool,
    stall: bool,
    native_readback: bool,
}

impl RecordingDecoder {
    fn new() -> Self {
        Self {
            stream_info: StreamInfo {
                format: DecodedFormat::NV12,
                coded_resolution: Resolution::from((4, 2)),
                display_resolution: Resolution::from((2, 2)),
                min_num_frames: 2,
            },
            events: VecDeque::new(),
            delayed: None,
            poll_signal: ReadyFramesQueue::new().unwrap(),
            consumed: Vec::new(),
            allocation_resolutions: Vec::new(),
            needs_format: true,
            empty_control_transitions: 0,
            fail_decode: false,
            fail_sync: false,
            fail_flush: false,
            stall: false,
            native_readback: false,
        }
    }
}

impl StatelessVideoDecoder for RecordingDecoder {
    type Handle = OutputHandle;
    fn decode(
        &mut self,
        timestamp: u64,
        bitstream: &[u8],
        alloc_cb: &mut dyn FnMut() -> Option<TestFrame>,
    ) -> Result<usize, DecodeError> {
        if self.fail_decode {
            return Err(DecodeError::ParseFrameError("fake parse failure".into()));
        }
        if self.stall {
            return Err(DecodeError::NotEnoughOutputBuffers(1));
        }
        if self.empty_control_transitions > 0 {
            self.empty_control_transitions -= 1;
            return Err(DecodeError::CheckEvents);
        }
        if self.needs_format {
            self.needs_format = false;
            self.events.push_back(DecoderEvent::FormatChanged);
            return Err(DecodeError::CheckEvents);
        }
        self.consumed.push((timestamp, bitstream.to_vec()));
        if bitstream.len() > 1 {
            return Ok(1);
        }
        let mut frame = alloc_cb().ok_or(DecodeError::NotEnoughOutputBuffers(1))?;
        self.allocation_resolutions.push(frame.coded_resolution());
        let fill = bitstream[0];
        {
            let mapping = frame.map_mut().unwrap();
            for plane in mapping.get() {
                plane.borrow_mut().fill(fill);
            }
        }
        let native_image = self.native_readback.then(|| DecodedNv12Image {
            width: 4,
            height: 2,
            y_stride: 4,
            uv_stride: 4,
            y_plane: vec![fill + 1; 8],
            uv_plane: vec![fill + 1; 4],
        });
        let mut allocated = Some(frame);
        let backing = Handle::allocate(timestamp, &mut || allocated.take()).unwrap();
        let handle = OutputHandle { backing, native_image, fail_sync: self.fail_sync };
        if timestamp == 0 {
            self.events.push_back(DecoderEvent::FrameReady(handle));
        } else {
            self.delayed = Some(handle);
        }
        Ok(1)
    }
    fn flush(&mut self) -> Result<(), DecodeError> {
        if self.fail_flush {
            return Err(DecodeError::DecoderError(anyhow!("fake flush failure")));
        }
        if let Some(handle) = self.delayed.take() {
            self.events.push_back(DecoderEvent::FrameReady(handle));
        }
        Ok(())
    }
    fn stream_info(&self) -> Option<&StreamInfo> {
        Some(&self.stream_info)
    }
    fn next_event(&mut self) -> Option<DecoderEvent<Self::Handle>> {
        self.events.pop_front()
    }
    fn poll_fd(&self) -> BorrowedFd {
        self.poll_signal.poll_fd()
    }
}

#[test]
fn packets_reach_consumer_in_order_including_partial_input_and_flush() {
    let mut decoder = RecordingDecoder::new();
    let mut output = Vec::new();
    decode_packets(&mut decoder, [&[9, 1][..], &[2][..]], &mut |handle| {
        output.push((handle.timestamp(), read_visible_nv12(&handle).unwrap()));
    })
    .unwrap();
    assert_eq!(output, vec![(0, vec![1; 6]), (1, vec![2; 6])]);
    assert_eq!(decoder.consumed, vec![(0, vec![9, 1]), (0, vec![1]), (1, vec![2])]);
    assert_eq!(decoder.allocation_resolutions, vec![Resolution::from((4, 2)); 2]);
}

#[test]
fn packet_outputs_pass_ordered_crc_without_coded_padding() {
    test_decode_stream(
        |decoder, _, consumer| decode_packets(decoder, [&[1][..], &[2][..]], consumer),
        RecordingDecoder::new(),
        &TestStream { stream: b"", crcs: "909c5733\nf37f4c83" },
        true,  // check_crcs
        false, // dump_yuv
    );
}

#[test]
fn native_decoded_surface_reaches_crc_consumer() {
    let mut decoder = RecordingDecoder::new();
    decoder.native_readback = true;
    test_decode_stream(
        |decoder, _, consumer| decode_packets(decoder, [&[0][..], &[1][..]], consumer),
        decoder,
        &TestStream { stream: b"", crcs: "909c5733\nf37f4c83" },
        true,  // check_crcs
        false, // dump_yuv
    );
}

#[test]
fn decode_sync_flush_and_allocation_failures_are_reported() {
    for failure in ["decode", "sync", "flush", "allocation"] {
        let mut decoder = RecordingDecoder::new();
        decoder.fail_decode = failure == "decode";
        decoder.fail_sync = failure == "sync";
        decoder.fail_flush = failure == "flush";
        decoder.stall = failure == "allocation";
        let mut output = Vec::new();
        let error =
            decode_packets(&mut decoder, [&[1][..]], &mut |handle| output.push(handle.timestamp()))
                .unwrap_err();
        assert!(!error.to_string().is_empty());
        if failure != "flush" {
            assert!(output.is_empty());
        }
    }
}

#[test]
#[should_panic(expected = "at frame 0")]
fn swapped_output_is_rejected_by_crc() {
    test_decode_stream(
        |decoder, _, consumer| decode_packets(decoder, [&[2][..], &[1][..]], consumer),
        RecordingDecoder::new(),
        &TestStream { stream: b"", crcs: "909c5733\nf37f4c83" },
        true,  // check_crcs
        false, // dump_yuv
    );
}

#[test]
#[should_panic(expected = "decoded less frames than expected")]
fn missing_output_is_rejected_even_when_crc_is_disabled() {
    test_decode_stream(
        |decoder, _, consumer| decode_packets(decoder, [&[1][..]], consumer),
        RecordingDecoder::new(),
        &TestStream { stream: b"", crcs: "909c5733\nf37f4c83" },
        false, // check_crcs: dummy count checks остаются обязательными
        false, // dump_yuv
    );
}

#[test]
#[should_panic(expected = "decoded more frames than expected")]
fn extra_output_is_rejected_even_when_crc_is_disabled() {
    test_decode_stream(
        |decoder, _, consumer| decode_packets(decoder, [&[1][..], &[2][..]], consumer),
        RecordingDecoder::new(),
        &TestStream { stream: b"", crcs: "909c5733" },
        false, // check_crcs
        false, // dump_yuv
    );
}

#[test]
fn one_empty_control_transition_still_delivers_the_frame() {
    let mut decoder = RecordingDecoder::new();
    decoder.empty_control_transitions = 1;
    let mut output = Vec::new();
    decode_packets(&mut decoder, [&[1][..]], &mut |handle| {
        output.push(read_visible_nv12(&handle).unwrap());
    })
    .unwrap();
    assert_eq!(output, vec![vec![1; 6]]);
}

#[test]
fn repeated_empty_control_transition_fails_without_delivering_a_frame() {
    let mut decoder = RecordingDecoder::new();
    decoder.empty_control_transitions = 2;
    let mut output = Vec::new();
    let error = decode_packets(&mut decoder, [&[1][..]], &mut |handle| {
        output.push(handle.timestamp());
    })
    .unwrap_err();
    assert!(error.to_string().contains("stalled during format transition"));
    assert!(output.is_empty());
}
