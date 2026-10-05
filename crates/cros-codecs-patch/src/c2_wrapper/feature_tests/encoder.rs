use super::*;
use crate::c2_wrapper::c2_encoder::{C2EncoderBackend, C2EncoderWorker};
use crate::c2_wrapper::C2EncodeJob;
use crate::encoder::{
    CodedBitstreamBuffer, EncodeError, EncodeResult, FrameMetadata, Tunings, VideoEncoder,
};
use crate::EncodedFormat;
use std::marker::PhantomData;

struct FakeBackend(BackendMode);
impl C2EncoderBackend for FakeBackend {
    type EncoderOptions = BackendMode;
    fn new(mode: BackendMode) -> Result<Self, String> {
        if matches!(mode, BackendMode::InitializationError) {
            return Err("fake encoder initialization failure".into());
        }
        Ok(Self(mode))
    }
    fn get_encoder<V: VideoFrame>(
        &mut self,
        _: DecodedFormat,
        _: EncodedFormat,
    ) -> Result<(Box<dyn VideoEncoder<V>>, Resolution, Resolution), String> {
        if matches!(self.0, BackendMode::OperationError) {
            return Err("fake encoder creation failure".into());
        }
        let size = stream_info().coded_resolution;
        Ok((Box::new(FakeEncoder::<V> { output: None, _frame: PhantomData }), size, size))
    }
}
struct FakeEncoder<V: VideoFrame> {
    output: Option<CodedBitstreamBuffer>,
    _frame: PhantomData<V>,
}
impl<V: VideoFrame> VideoEncoder<V> for FakeEncoder<V> {
    fn tune(&mut self, _: Tunings) -> EncodeResult<()> {
        Ok(())
    }
    fn encode(&mut self, metadata: FrameMetadata, frame: V) -> Result<(), EncodeError> {
        let mapping = frame.map().map_err(|_| EncodeError::InvalidInternalState)?;
        let bytes: Vec<u8> = mapping.get().into_iter().flatten().copied().collect();
        self.output = Some(CodedBitstreamBuffer::new(metadata, bytes));
        Ok(())
    }
    fn drain(&mut self) -> EncodeResult<()> {
        Ok(())
    }
    fn poll(&mut self) -> EncodeResult<Option<CodedBitstreamBuffer>> {
        Ok(self.output.take())
    }
}

#[test]
fn generic_encoder_delivers_input_pixels_as_fake_coded_output() {
    let ports = WorkerPorts::<C2EncodeJob<TestFrame>>::new();
    let worker = ports
        .build::<C2EncoderWorker<TestFrame, FakeBackend>>(
            Fourcc::from(b"NV12"),
            Fourcc::from(b"VP90"),
            BackendMode::Available,
        )
        .unwrap();
    let mut frame = TestFrame::new(&stream_info());
    {
        let mapping = frame.map_mut().unwrap();
        for plane in mapping.get() {
            plane.borrow_mut().fill(11);
        }
    }
    ports.run(worker, C2EncodeJob { input: Some(frame), timestamp: 23, ..Default::default() });
    let outputs = ports.outputs.lock().unwrap();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].timestamp, 23);
    assert_eq!(outputs[0].output, vec![11; 6]);
    assert_eq!(*ports.allocations.lock().unwrap(), 0);
    assert!(ports.errors.lock().unwrap().is_empty());
    assert_eq!(ports.hints.lock().unwrap()[0].min_num_frames, 0);
}

#[test]
fn backend_creation_errors_do_not_mutate_client_state() {
    for mode in [BackendMode::InitializationError, BackendMode::OperationError] {
        let ports = WorkerPorts::<C2EncodeJob<TestFrame>>::new();
        let error = ports
            .build::<C2EncoderWorker<TestFrame, FakeBackend>>(
                Fourcc::from(b"NV12"),
                Fourcc::from(b"VP90"),
                mode,
            )
            .err()
            .unwrap();
        assert!(error.contains("fake encoder"));
        ports.assert_creation_did_not_touch_client_state();
    }
}

#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
struct MissingBackend;
#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
impl C2EncoderBackend for MissingBackend {
    type EncoderOptions = ();
    fn new(_: ()) -> Result<Self, String> {
        Ok(Self)
    }
}

#[test]
#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
fn missing_encoder_returns_error_before_client_side_effects() {
    let ports = WorkerPorts::<C2EncodeJob<TestFrame>>::new();
    let error = ports
        .build::<C2EncoderWorker<TestFrame, MissingBackend>>(
            Fourcc::from(b"NV12"),
            Fourcc::from(b"VP90"),
            (),
        )
        .err()
        .unwrap();
    assert!(error.contains("unavailable without a backend implementation"));
    ports.assert_creation_did_not_touch_client_state();
}

#[test]
#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
fn rejected_encoder_keeps_preexisting_job_in_client_queue() {
    let ports = WorkerPorts::<C2EncodeJob<TestFrame>>::new();
    ports.queue.lock().unwrap().push_back(C2EncodeJob { timestamp: 41, ..Default::default() });
    assert!(ports
        .build::<C2EncoderWorker<TestFrame, MissingBackend>>(
            Fourcc::from(b"NV12"),
            Fourcc::from(b"VP90"),
            ()
        )
        .is_err());
    let queued = ports.queue.lock().unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].timestamp, 41);
    assert_eq!(*ports.allocations.lock().unwrap(), 0);
    assert_eq!(*ports.state.lock().unwrap(), C2State::C2Running);
}
