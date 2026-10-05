// Copyright 2022 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Общий test-only путь packet → decoder → выходные кадры → последовательные CRC.

use super::DecodeError;
use crate::backend::dummy::decoder::TestFrame;
use crate::decoder::{DecoderEvent, StreamInfo};
use crate::video_frame::VideoFrame;
use anyhow::{anyhow, bail, Context};

use crate::decoder::stateless::StatelessVideoDecoder;
use crate::decoder::DecodedHandle;

/// Stream that can be used in tests, along with the CRC32 of all of its frames.
pub struct TestStream {
    /// Bytestream to decode.
    pub stream: &'static [u8],
    /// Expected CRC for each frame, one per line.
    pub crcs: &'static str,
}

/// Run the codec-specific `decoding_loop` on a `decoder` with a given `test`, linearly
/// decoding the stream until its end.
///
/// If `check_crcs` is `true`, then the expected CRCs of the decoded images are compared
/// against the existing result. We may want to set this to false when using a decoder backend
/// that does not produce actual frames.
///
/// `dump_yuv` will dump all the decoded frames into `/tmp/framexxx.yuv`. Set this to true in
/// order to debug the output of the test.
pub fn test_decode_stream<D, H, L>(
    decoding_loop: L,
    mut decoder: D,
    test: &TestStream,
    check_crcs: bool,
    dump_yuv: bool,
) where
    H: DecodedHandle,
    D: StatelessVideoDecoder<Handle = H>,
    L: Fn(&mut D, &[u8], &mut dyn FnMut(H)) -> anyhow::Result<()>,
{
    let mut crcs = test.crcs.lines().enumerate();

    decoding_loop(&mut decoder, test.stream, &mut |handle| {
        let (frame_num, expected_crc) = crcs.next().expect("decoded more frames than expected");

        if check_crcs || dump_yuv {
            handle.sync().unwrap();
            let nv12 = read_visible_nv12(&handle).unwrap();

            if dump_yuv {
                std::fs::write(format!("/tmp/frame{:03}.yuv", frame_num), &nv12).unwrap();
            }

            if check_crcs {
                let frame_crc = format!("{:08x}", crc32fast::hash(&nv12));
                assert_eq!(frame_crc, expected_crc, "at frame {}", frame_num);
            }
        }
    })
    .unwrap();

    assert_eq!(crcs.next(), None, "decoded less frames than expected");
}
/// Копирует видимый NV12 без coded padding; CRC fixtures считают именно эти байты.
fn read_visible_nv12<H: DecodedHandle>(handle: &H) -> anyhow::Result<Vec<u8>> {
    let visible = handle.display_resolution();
    let width = visible.width as usize;
    let height = visible.height as usize;
    let chroma_width = width.div_ceil(2) * 2;
    let chroma_height = height.div_ceil(2);
    let mut bytes = Vec::with_capacity(width * height + chroma_width * chroma_height);
    if let Some(image) = handle.nv12_image()? {
        copy_rows(&mut bytes, &image.y_plane, image.y_stride as usize, width, height)?;
        copy_rows(
            &mut bytes,
            &image.uv_plane,
            image.uv_stride as usize,
            chroma_width,
            chroma_height,
        )?;
    } else {
        let frame = handle.video_frame();
        if frame.fourcc() != crate::Fourcc::from(b"NV12") {
            bail!("CRC harness requires NV12, got {:?}", frame.fourcc());
        }
        let pitches = frame.get_plane_pitch();
        let mapping = frame.map().map_err(|error| anyhow!(error))?;
        let planes = mapping.get();
        if planes.len() != 2 || pitches.len() != 2 {
            bail!("NV12 mapping must expose two planes and pitches");
        }
        copy_rows(&mut bytes, planes[0], pitches[0], width, height)?;
        copy_rows(&mut bytes, planes[1], pitches[1], chroma_width, chroma_height)?;
    }
    Ok(bytes)
}

fn copy_rows(
    output: &mut Vec<u8>,
    plane: &[u8],
    pitch: usize,
    width: usize,
    height: usize,
) -> anyhow::Result<()> {
    if pitch < width {
        bail!("NV12 pitch is smaller than visible row");
    }
    for row in 0..height {
        let start = row.checked_mul(pitch).context("NV12 row offset overflow")?;
        let end = start.checked_add(width).context("NV12 row end overflow")?;
        output.extend_from_slice(plane.get(start..end).context("truncated NV12 plane")?);
    }
    Ok(())
}

/// Выдаёт все события перед повтором input; FormatChanged обновляет allocation geometry.
fn drain_events<D>(
    decoder: &mut D,
    stream_info: &mut Option<StreamInfo>,
    on_frame: &mut dyn FnMut(D::Handle),
) -> anyhow::Result<usize>
where
    D: StatelessVideoDecoder,
{
    let mut events = 0;
    while let Some(event) = decoder.next_event() {
        events += 1;
        match event {
            DecoderEvent::FrameReady(handle) => {
                // Даже non-blocking decoder может вернуть ещё pending hardware picture.
                handle.sync()?;
                on_frame(handle);
            }
            DecoderEvent::FormatChanged => {
                *stream_info = Some(
                    decoder.stream_info().context("format event without stream info")?.clone(),
                );
            }
        }
    }
    Ok(events)
}

/// Декодирует все packets, учитывая частичное потребление, backpressure и EOF flush.
/// Allocation остаётся у клиента; удалённые frame_pool/try_format API не нужны.
pub(crate) fn decode_packets<D, I, P>(
    decoder: &mut D,
    packets: I,
    on_frame: &mut dyn FnMut(D::Handle),
) -> anyhow::Result<()>
where
    D: StatelessVideoDecoder,
    D::Handle: DecodedHandle<Frame = TestFrame>,
    I: IntoIterator<Item = P>,
    P: AsRef<[u8]>,
{
    let mut stream_info = None;
    for (timestamp, packet) in packets.into_iter().enumerate() {
        let mut remaining = packet.as_ref();
        let mut retried_empty_control_transition = false;
        while !remaining.is_empty() {
            drain_events(decoder, &mut stream_info, on_frame)?;
            let mut alloc_cb = || stream_info.as_ref().map(TestFrame::new);
            match decoder.decode(timestamp as u64, remaining, &mut alloc_cb) {
                Ok(consumed) => {
                    if consumed == 0 || consumed > remaining.len() {
                        bail!(
                            "decoder made invalid input progress: {consumed}/{}",
                            remaining.len()
                        );
                    }
                    remaining = &remaining[consumed..];
                    retried_empty_control_transition = false;
                }
                Err(DecodeError::CheckEvents) => {
                    let events = drain_events(decoder, &mut stream_info, on_frame)?;
                    // DRC сначала переводит decoder в FlushingForDRC, даже если
                    // ready queue уже пуста. Следующий decode выполнит reset_backend
                    // и выдаст FormatChanged. Разрешаем один такой переход без события.
                    if events == 0 && retried_empty_control_transition {
                        bail!("decoder stalled during format transition");
                    }
                    retried_empty_control_transition = events == 0;
                }
                Err(DecodeError::NotEnoughOutputBuffers(needed)) => {
                    if drain_events(decoder, &mut stream_info, on_frame)? == 0 {
                        bail!("decoder stalled waiting for {needed} output buffers");
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    decoder.flush()?;
    drain_events(decoder, &mut stream_info, on_frame)?;
    Ok(())
}

mod harness;
