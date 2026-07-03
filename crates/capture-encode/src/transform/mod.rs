//! 帧变换：编码前像素 / 采样格式转换（与采集解耦）。

use ffmpeg_next as ffmpeg;
use ffmpeg::format::{Pixel, Sample};
use ffmpeg::frame;
use ffmpeg::software::resampling::context::Context as ResampleContext;
use ffmpeg::software::scaling::{context::Context, flag::Flags};
use ffmpeg::ChannelLayout;

/// 像素格式 + 尺寸转换（供编码器输入）。
pub struct PixelConverter {
    context: Context,
}

impl PixelConverter {
    pub fn new(
        src_fmt: Pixel,
        src_w: u32,
        src_h: u32,
        dst_fmt: Pixel,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<Self, ffmpeg::Error> {
        Ok(Self {
            context: Context::get(
                src_fmt,
                src_w,
                src_h,
                dst_fmt,
                dst_w,
                dst_h,
                Flags::BILINEAR,
            )?,
        })
    }

    pub fn convert(&mut self, src: &frame::Video, dst: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        self.context.run(src, dst)
    }
}

/// 音频采样格式 / 声道 / 采样率转换（供 AAC 编码器输入）。
pub struct SampleConverter {
    context: ResampleContext,
    dst_layout: ChannelLayout,
    dst_rate: u32,
    dst_format: Sample,
}

impl SampleConverter {
    pub fn new(
        src_fmt: Sample,
        src_layout: ChannelLayout,
        src_rate: u32,
        dst_fmt: Sample,
        dst_layout: ChannelLayout,
        dst_rate: u32,
    ) -> Result<Self, ffmpeg::Error> {
        Ok(Self {
            context: ResampleContext::get(
                src_fmt,
                src_layout,
                src_rate,
                dst_fmt,
                dst_layout,
                dst_rate,
            )?,
            dst_layout,
            dst_rate,
            dst_format: dst_fmt,
        })
    }

    pub fn convert(&mut self, src: &frame::Audio, dst: &mut frame::Audio) -> Result<(), ffmpeg::Error> {
        unsafe {
            ffmpeg::ffi::av_frame_unref(dst.as_mut_ptr());
        }
        dst.set_format(self.dst_format);
        dst.set_channel_layout(self.dst_layout);
        dst.set_rate(self.dst_rate);
        self.context.run(src, dst).map(|_| ())
    }
}
