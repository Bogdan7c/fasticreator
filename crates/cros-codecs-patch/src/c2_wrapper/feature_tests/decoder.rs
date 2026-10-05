use super::*;
use crate::c2_wrapper::c2_decoder::{C2DecoderBackend, C2DecoderWorker};
use crate::c2_wrapper::C2DecodeJob;
use crate::decoder::stateless::{DecodeError, DynStatelessVideoDecoder, StatelessVideoDecoder};
use crate::decoder::{DecodedHandle, DecoderEvent};
use crate::EncodedFormat;
use std::marker::PhantomData;
use std::os::fd::{AsFd, BorrowedFd};

struct FakeBackend(BackendMode);
impl C2DecoderBackend for FakeBackend {
    type DecoderOptions = BackendMode;
    fn new(mode: BackendMode) -> Result<Self, String> {
        if matches!(mode, BackendMode::InitializationError) {
            return Err("fake decoder initialization failure".into());
        }
        Ok(Self(mode))
    }
    fn supported_output_formats(&self) -> Vec<Fourcc> {
        vec![Fourcc::from(b"NV12")]
    }
    fn get_decoder<V: VideoFrame>(
        &mut self,
        _: EncodedFormat,
    ) -> Result<DynStatelessVideoDecoder<V>, String> {
        if matches!(self.0, BackendMode::OperationError) {
            return Err("fake decoder creation failure".into());
        }
        Ok(FakeDecoder::<V> { signal: EventFd::new().unwrap(), frame: None, _frame: PhantomData }
            .into_trait_object())
    }
}
struct FrameHandle<V: VideoFrame>(Arc<V>);
impl<V: VideoFrame> DecodedHandle for FrameHandle<V> {
    type Frame = V;
    fn video_frame(&self) -> Arc<V> {
        self.0.clone()
    }
    fn timestamp(&self) -> u64 {
        0
    }
    fn coded_resolution(&self) -> Resolution {
        self.0.resolution()
    }
    fn display_resolution(&self) -> Resolution {
        self.0.resolution()
    }
    fn is_ready(&self) -> bool {
        true
    }
    fn sync(&self) -> anyhow::Result<()> {
        Ok(())
    }
}
struct FakeDecoder<V: VideoFrame> {
    signal: EventFd,
    frame: Option<FrameHandle<V>>,
    _frame: PhantomData<V>,
}
impl<V: VideoFrame> StatelessVideoDecoder for FakeDecoder<V> {
    type Handle = FrameHandle<V>;
    fn decode(
        &mut self,
        _: u64,
        bitstream: &[u8],
        alloc_cb: &mut dyn FnMut() -> Option<V>,
    ) -> Result<usize, DecodeError> {
        let mut frame = alloc_cb().ok_or(DecodeError::NotEnoughOutputBuffers(1))?;
        {
            let mapping = frame.map_mut().unwrap();
            for plane in mapping.get() {
                plane.borrow_mut().fill(bitstream[0]);
            }
        }
        self.frame = Some(FrameHandle(Arc::new(frame)));
        self.signal.write(1).unwrap();
        Ok(bitstream.len())
    }
    fn flush(&mut self) -> Result<(), DecodeError> {
        Ok(())
    }
    fn stream_info(&self) -> Option<&StreamInfo> {
        None
    }
    fn next_event(&mut self) -> Option<DecoderEvent<Self::Handle>> {
        self.frame.take().map(|frame| {
            self.signal.read().unwrap();
            DecoderEvent::FrameReady(frame)
        })
    }
    fn poll_fd(&self) -> BorrowedFd {
        self.signal.as_fd()
    }
}

#[test]
fn direct_decoder_delivers_allocated_pixels_to_client() {
    let ports = WorkerPorts::<C2DecodeJob<TestFrame>>::new();
    let worker = ports
        .build::<C2DecoderWorker<TestFrame, FakeBackend>>(
            Fourcc::from(b"VP80"),
            Fourcc::from(b"NV12"),
            BackendMode::Available,
        )
        .unwrap();
    ports.run(worker, C2DecodeJob { input: vec![7], ..Default::default() });
    let outputs = ports.outputs.lock().unwrap();
    assert_eq!(outputs.len(), 1);
    let frame = outputs[0].output.as_ref().unwrap();
    assert_eq!(frame.map().unwrap().get()[0], &[7; 4]);
    assert_eq!(*ports.allocations.lock().unwrap(), 1);
    assert!(ports.errors.lock().unwrap().is_empty());
}

#[test]
fn backend_creation_errors_do_not_mutate_client_state() {
    for mode in [BackendMode::InitializationError, BackendMode::OperationError] {
        let ports = WorkerPorts::<C2DecodeJob<TestFrame>>::new();
        let error = ports
            .build::<C2DecoderWorker<TestFrame, FakeBackend>>(
                Fourcc::from(b"VP80"),
                Fourcc::from(b"NV12"),
                mode,
            )
            .err()
            .unwrap();
        assert!(error.contains("fake decoder"));
        ports.assert_creation_did_not_touch_client_state();
    }
}

#[test]
#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
fn unavailable_conversion_is_rejected_without_allocation_or_output() {
    let ports = WorkerPorts::<C2DecodeJob<TestFrame>>::new();
    let error = ports
        .build::<C2DecoderWorker<TestFrame, FakeBackend>>(
            Fourcc::from(b"VP80"),
            Fourcc::from(b"I420"),
            BackendMode::Available,
        )
        .err()
        .unwrap();
    assert!(error.contains("requires a VAAPI or V4L2 backend"));
    ports.assert_creation_did_not_touch_client_state();
}
