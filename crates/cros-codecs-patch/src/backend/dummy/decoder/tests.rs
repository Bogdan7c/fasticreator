//! Allocation/reset не должны терять timestamp, выделять кадр второго поля или чужие leases.

use super::*;
use crate::decoder::stateless::h264::StatelessH264DecoderBackend;
use crate::video_frame::VideoFrame;

#[test]
fn allocation_failure_and_reset_preserve_output_frame_and_field_ownership() {
    let mut backend = Backend::new();
    let stream_info = backend.stream_info().unwrap().clone();
    assert!(matches!(
        backend.new_picture(17, &mut || None),
        Err(NewPictureError::OutOfOutputBuffers)
    ));
    let mut allocations = 0;
    let first = backend
        .new_picture(17, &mut || {
            allocations += 1;
            Some(TestFrame::new(&stream_info))
        })
        .unwrap();
    let first = backend.submit_picture(first).unwrap();
    let second = backend.new_field_picture(18, &first).unwrap();
    let second = backend.submit_picture(second).unwrap();
    backend.reset_backend().unwrap();
    assert_eq!(allocations, 1);
    assert_eq!(first.timestamp(), 17);
    assert_eq!(second.timestamp(), 18);
    assert!(Arc::ptr_eq(&first.video_frame(), &second.video_frame()));
    assert_eq!(backend.stream_info().unwrap().coded_resolution, stream_info.coded_resolution);
    // Consumer читает оба handles после reset; backend не владеет их освобождением.
    drop(backend);
    first.sync().unwrap();
    second.sync().unwrap();
    assert_eq!(first.video_frame().resolution(), stream_info.display_resolution);
    assert_eq!(
        second.video_frame().map().unwrap().get()[0].len(),
        stream_info.coded_resolution.get_area()
    );
}
