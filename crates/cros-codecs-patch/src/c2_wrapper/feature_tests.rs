//! Generic worker проходит до output callback; отсутствие backend не считается успехом.

use super::{C2State, C2Status, C2Worker, Job};
use crate::backend::dummy::decoder::TestFrame;
use crate::decoder::StreamInfo;
use crate::video_frame::VideoFrame;
use crate::{DecodedFormat, Fourcc, Resolution};
use nix::sys::eventfd::EventFd;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

mod decoder;
mod encoder;

#[derive(Clone, Copy)]
enum BackendMode {
    Available,
    InitializationError,
    OperationError,
}

fn stream_info() -> StreamInfo {
    StreamInfo {
        format: DecodedFormat::NV12,
        coded_resolution: Resolution::from((2, 2)),
        display_resolution: Resolution::from((2, 2)),
        min_num_frames: 1,
    }
}

/// Ports сохраняют наблюдаемость без чтения приватных полей worker.
struct WorkerPorts<J: Job> {
    wake: Arc<EventFd>,
    state: Arc<Mutex<C2State>>,
    queue: Arc<Mutex<VecDeque<J>>>,
    outputs: Arc<Mutex<Vec<J>>>,
    errors: Arc<Mutex<Vec<C2Status>>>,
    hints: Arc<Mutex<Vec<StreamInfo>>>,
    allocations: Arc<Mutex<usize>>,
}

impl<J: Job> WorkerPorts<J> {
    fn new() -> Self {
        Self {
            wake: Arc::new(EventFd::new().unwrap()),
            state: Arc::new(Mutex::new(C2State::C2Running)),
            queue: Arc::new(Mutex::new(VecDeque::new())),
            outputs: Arc::new(Mutex::new(Vec::new())),
            errors: Arc::new(Mutex::new(Vec::new())),
            hints: Arc::new(Mutex::new(Vec::new())),
            allocations: Arc::new(Mutex::new(0)),
        }
    }

    fn build<W>(&self, input: Fourcc, output: Fourcc, options: W::Options) -> Result<W, String>
    where
        W: C2Worker<J>,
        J: Job<Frame = TestFrame>,
    {
        let output_jobs = self.outputs.clone();
        let errors = self.errors.clone();
        let hints = self.hints.clone();
        let allocations = self.allocations.clone();
        let state = self.state.clone();
        W::new(
            input,
            output,
            self.wake.clone(),
            Arc::new(Mutex::new(move |error| errors.lock().unwrap().push(error))),
            Arc::new(Mutex::new(move |job| {
                output_jobs.lock().unwrap().push(job);
                *state.lock().unwrap() = C2State::C2Stopped;
            })),
            self.queue.clone(),
            self.state.clone(),
            Arc::new(Mutex::new(move |info| hints.lock().unwrap().push(info))),
            Arc::new(Mutex::new(move || {
                *allocations.lock().unwrap() += 1;
                Some(TestFrame::new(&stream_info()))
            })),
            options,
        )
    }

    fn run<W: C2Worker<J>>(&self, mut worker: W, job: J) {
        self.queue.lock().unwrap().push_back(job);
        self.wake.write(1).unwrap();
        worker.process_loop();
    }

    fn assert_creation_did_not_touch_client_state(&self) {
        assert_eq!(*self.state.lock().unwrap(), C2State::C2Running);
        assert!(self.queue.lock().unwrap().is_empty());
        assert!(self.outputs.lock().unwrap().is_empty());
        assert!(self.errors.lock().unwrap().is_empty());
        assert!(self.hints.lock().unwrap().is_empty());
        assert_eq!(*self.allocations.lock().unwrap(), 0);
    }
}

#[test]
fn generic_pool_keeps_old_frame_alive_without_returning_it_to_resized_pool() {
    use crate::video_frame::frame_pool::FramePool;
    let mut pool = FramePool::new(TestFrame::new);
    assert!(pool.alloc().is_none());
    pool.resize(&stream_info());
    let old = pool.alloc().unwrap();
    assert!(pool.alloc().is_none());
    let mut resized = stream_info();
    resized.coded_resolution = Resolution::from((4, 2));
    resized.display_resolution = resized.coded_resolution;
    pool.resize(&resized);
    let current = pool.alloc().unwrap();
    assert_eq!(old.resolution(), Resolution::from((2, 2)));
    assert_eq!(old.map().unwrap().get()[0].len(), 4);
    drop(old);
    assert!(pool.alloc().is_none());
    assert_eq!(current.map().unwrap().get()[0].len(), 8);
    drop(current);
    let recycled = pool.alloc().unwrap();
    assert_eq!(recycled.resolution(), Resolution::from((4, 2)));
    assert!(pool.alloc().is_none());
}
