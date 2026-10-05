// Copyright 2023 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! ccdec, a simple decoder program using cros-codecs. Capable of computing MD5 checksums from the
//! input and writing the raw decoded frames to a file.

#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::borrow::Cow;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::fs::File;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::io::Read;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::io::Write;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::path::PathBuf;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::sync::Arc;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::sync::Mutex;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::thread;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::time::Duration;

#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::bitstream_utils::IvfIterator;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::bitstream_utils::NalIterator;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::c2_wrapper::c2_decoder::C2DecoderWorker;
#[cfg(feature = "v4l2")]
use cros_codecs::c2_wrapper::c2_v4l2_decoder::C2V4L2Decoder;
#[cfg(feature = "v4l2")]
use cros_codecs::c2_wrapper::c2_v4l2_decoder::C2V4L2DecoderOptions;
#[cfg(feature = "vaapi")]
use cros_codecs::c2_wrapper::c2_vaapi_decoder::C2VaapiDecoder;
#[cfg(feature = "vaapi")]
use cros_codecs::c2_wrapper::c2_vaapi_decoder::C2VaapiDecoderOptions;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::c2_wrapper::C2DecodeJob;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::c2_wrapper::C2Status;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::c2_wrapper::C2Wrapper;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::c2_wrapper::DrainMode;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::codec::h264::parser::Nalu as H264Nalu;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::codec::h265::parser::Nalu as H265Nalu;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::decoder::StreamInfo;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::image_processing::nv12_to_i420;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::utils::align_up;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::frame_pool::FramePool;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::frame_pool::PooledVideoFrame;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::gbm_video_frame::GbmDevice;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::gbm_video_frame::GbmUsage;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::generic_dma_video_frame::GenericDmaVideoFrame;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::VideoFrame;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::UV_PLANE;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::video_frame::Y_PLANE;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::DecodedFormat;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::EncodedFormat;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use cros_codecs::Fourcc;

#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::md5::md5_digest;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::md5::MD5Context;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::util::decide_output_file_name;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::util::golden_md5s;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::util::Args;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
use crate::util::Md5Computation;

#[cfg(any(test, feature = "vaapi", feature = "v4l2"))]
mod md5;
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
mod util;

// Returns the frame iterator for IVF file.
#[cfg(any(feature = "vaapi", feature = "v4l2"))]
fn create_vpx_frame_iterator(input: &[u8]) -> Box<dyn Iterator<Item = Cow<[u8]>> + '_> {
    Box::new(IvfIterator::new(input).map(Cow::Borrowed))
}

#[cfg(any(feature = "vaapi", feature = "v4l2"))]
fn main() {
    env_logger::init();

    let args: Args = argh::from_env();

    let mut input = File::open(&args.input).expect("error opening input file");

    assert!(
        args.output_format == DecodedFormat::I420,
        "Only I420 currently supported by VA-API ccdec"
    );

    let input = {
        let mut buf = Vec::new();
        input.read_to_end(&mut buf).expect("error reading input file");
        buf
    };

    let mut output = if !args.multiple_output_files {
        args.output.as_ref().map(|p| File::create(p).expect("error creating output file"))
    } else {
        None
    };

    let golden_iter = Arc::new(Mutex::new(golden_md5s(&args.golden).into_iter()));

    let frame_iter =
        match args.input_format {
            EncodedFormat::H264 => Box::new(NalIterator::<H264Nalu>::new(&input))
                as Box<dyn Iterator<Item = Cow<[u8]>>>,
            EncodedFormat::H265 => Box::new(NalIterator::<H265Nalu>::new(&input))
                as Box<dyn Iterator<Item = Cow<[u8]>>>,
            _ => create_vpx_frame_iterator(&input),
        };

    let mut _md5_context = Arc::new(Mutex::new(MD5Context::new()));
    let md5_context = _md5_context.clone();

    let mut output_filename_idx = 0;
    let need_per_frame_md5 = match args.compute_md5 {
        Some(Md5Computation::Frame) => true,
        _ => args.golden.is_some(),
    };
    let stream_mode = Some(Md5Computation::Stream) == args.compute_md5;

    let gbm_device = Arc::new(
        GbmDevice::open(PathBuf::from("/dev/dri/renderD128")).expect("Could not open GBM device!"),
    );
    let framepool = Arc::new(Mutex::new(FramePool::new(move |stream_info: &StreamInfo| {
        <Arc<GbmDevice> as Clone>::clone(&gbm_device)
            .new_frame(
                Fourcc::from(b"NV12"),
                stream_info.display_resolution,
                stream_info.coded_resolution,
                GbmUsage::Decode,
            )
            .expect("Could not allocate frame for frame pool!")
            .to_generic_dma_video_frame()
            .expect("Could not export GBM frame to DMA frame!")
    })));
    // This is a workaround to get "copy by clone" semantics for closure variable capture since
    // Rust lacks the appropriate syntax to express this concept.
    let _framepool = framepool.clone();
    let framepool_hint_cb = move |stream_info: StreamInfo| {
        (*_framepool.lock().unwrap()).resize(&stream_info);
    };
    let alloc_cb = move || (*framepool.lock().unwrap()).alloc();

    let frames_needed = Arc::new(AtomicU64::new((*golden_iter.lock().unwrap()).len() as u64));

    let _frames_needed = frames_needed.clone();
    let on_new_frame = move |job: C2DecodeJob<PooledVideoFrame<GenericDmaVideoFrame>>| {
        if args.output.is_none() && args.compute_md5.is_none() && args.golden.is_none() {
            return;
        }
        let width = job.output.as_ref().unwrap().resolution().width as usize;
        let height = job.output.as_ref().unwrap().resolution().height as usize;
        let luma_size = job.output.as_ref().unwrap().resolution().get_area();
        let chroma_size = align_up(width, 2) / 2 * align_up(height, 2) / 2;
        let mut frame_data: Vec<u8> = vec![0; luma_size + 2 * chroma_size];
        let (dst_y, dst_uv) = frame_data.split_at_mut(luma_size);
        let (dst_u, dst_v) = dst_uv.split_at_mut(chroma_size);
        {
            let src_pitches = job.output.as_ref().unwrap().get_plane_pitch();
            let src_mapping =
                job.output.as_ref().unwrap().map().expect("Failed to map output frame!");
            let src_planes = src_mapping.get();
            nv12_to_i420(
                src_planes[Y_PLANE],
                src_pitches[Y_PLANE],
                dst_y,
                width,
                src_planes[UV_PLANE],
                src_pitches[UV_PLANE],
                dst_u,
                align_up(width, 2) / 2,
                dst_v,
                align_up(width, 2) / 2,
                width,
                height,
            );
        }

        if args.multiple_output_files {
            let file_name = decide_output_file_name(
                args.output.as_ref().expect("multiple_output_files need output to be set"),
                output_filename_idx,
            );

            let mut output = File::create(file_name).expect("error creating output file");
            output_filename_idx += 1;
            output.write_all(&frame_data).expect("failed to write to output file");
        } else if let Some(output) = &mut output {
            output.write_all(&frame_data).expect("failed to write to output file");
        }

        let frame_md5: String =
            if need_per_frame_md5 { md5_digest(&frame_data) } else { "".to_string() };

        match args.compute_md5 {
            None => (),
            Some(Md5Computation::Frame) => println!("{}", frame_md5),
            Some(Md5Computation::Stream) => (*md5_context.lock().unwrap()).consume(&frame_data),
        }

        if args.golden.is_some() {
            assert_eq!(frame_md5, (*golden_iter.lock().unwrap()).next().unwrap());
            (*_frames_needed).fetch_sub(1, Ordering::SeqCst);
        }
    };

    let error_cb = move |_status: C2Status| {
        panic!("Unrecoverable decoding error!");
    };

    #[cfg(feature = "vaapi")]
    let mut decoder: C2Wrapper<_, C2DecoderWorker<_, C2VaapiDecoder>> = C2Wrapper::new(
        Fourcc::from(args.input_format),
        // TODO: Support other pixel formats
        Fourcc::from(b"NV12"),
        error_cb,
        on_new_frame,
        framepool_hint_cb,
        alloc_cb,
        C2VaapiDecoderOptions { libva_device_path: args.libva_device },
    );
    #[cfg(feature = "v4l2")]
    let mut decoder: C2Wrapper<_, C2DecoderWorker<_, C2V4L2Decoder>> = C2Wrapper::new(
        Fourcc::from(args.input_format),
        // TODO: Support other pixel formats
        Fourcc::from(b"NV12"),
        error_cb,
        on_new_frame,
        framepool_hint_cb,
        alloc_cb,
        C2V4L2DecoderOptions { video_device_path: None },
    );
    let _ = decoder.start();

    for input_frame in frame_iter {
        decoder.queue(vec![C2DecodeJob {
            input: input_frame.as_ref().to_vec(),
            ..Default::default()
        }]);
    }
    decoder.drain(DrainMode::EOSDrain);

    while decoder.is_alive() {
        thread::sleep(Duration::from_millis(10));
    }
    decoder.stop();

    assert!((*frames_needed).load(Ordering::SeqCst) == 0, "Not all frames were output.");

    if stream_mode {
        println!("{}", (*_md5_context.lock().unwrap()).flush());
    }
}

// Examples сохраняют required-features=[backend] для обоих hardware вариантов.
// Backend-only executable честно завершается ошибкой до файлов/device I/O.
#[cfg(not(any(feature = "vaapi", feature = "v4l2")))]
fn main() -> Result<(), &'static str> {
    Err("This example requires a VAAPI or V4L2 backend; enable --features vaapi or --features v4l2")
}
