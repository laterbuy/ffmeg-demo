use std::ffi::CString;

use ffmpeg_next as ffmpeg;
use ffmpeg::format::context::Input;
use ffmpeg::{codec, device, format, frame, media, Dictionary, Format};

use super::{CaptureConfig, CaptureTarget};
use crate::x11;

fn find_input_format(name: &str) -> Option<format::Input> {
    let cname = CString::new(name).ok()?;
    unsafe {
        let ptr = ffmpeg::ffi::av_find_input_format(cname.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(format::Input::wrap(ptr as *mut _))
        }
    }
}

pub fn validate() -> Result<(), ffmpeg::Error> {
    device::register_all();
    find_input_format("x11grab")
        .ok_or(ffmpeg::Error::InvalidData)
        .map(|_| ())
}

pub fn capture_spec(config: &CaptureConfig) -> String {
    let mut parts = vec![
        format!("x11grab display={}", config.display),
        format!("framerate={}", config.max_framerate),
    ];
    match config.target {
        CaptureTarget::Monitor(idx) => {
            if let Ok(m) = x11::monitor_at(&config.display, idx) {
                parts.push(format!(
                    "monitor={idx} {}x{}@({},{})",
                    m.width, m.height, m.x, m.y
                ));
            } else {
                parts.push(format!("monitor={idx}"));
            }
        }
        CaptureTarget::Window(id) => parts.push(format!("window_id=0x{id:x}")),
    }
    parts.join(" ")
}

/// X11 桌面/窗口采集（`x11grab` 输入设备），与编码解耦。
pub struct X11Capture {
    input: Input,
    stream_index: usize,
    decoder: codec::decoder::Video,
}

impl X11Capture {
    pub fn open(config: &CaptureConfig) -> Result<Self, ffmpeg::Error> {
        device::register_all();

        let iformat = find_input_format("x11grab").ok_or(ffmpeg::Error::InvalidData)?;

        let mut opts = Dictionary::new();
        opts.set("framerate", &config.max_framerate.to_string());
        opts.set("draw_mouse", "1");

        match config.target {
            CaptureTarget::Window(id) => {
                opts.set("window_id", &format!("0x{id:x}"));
            }
            CaptureTarget::Monitor(idx) => {
                let mon = x11::monitor_at(&config.display, idx).map_err(|e| {
                    eprintln!("[x11] {e}");
                    ffmpeg::Error::InvalidData
                })?;
                opts.set("grab_x", &mon.x.to_string());
                opts.set("grab_y", &mon.y.to_string());
                opts.set("video_size", &format!("{}x{}", mon.width, mon.height));
                eprintln!(
                    "[x11] 显示器 {idx}: {} ({}x{} @ {},{})",
                    mon.name, mon.width, mon.height, mon.x, mon.y
                );
            }
        }

        let ctx = format::open_with(&config.display, &Format::Input(iformat), opts)?;
        let input = ctx.input();
        let stream = input
            .streams()
            .best(media::Type::Video)
            .ok_or(ffmpeg::Error::StreamNotFound)?;
        let stream_index = stream.index();

        let context = codec::context::Context::from_parameters(stream.parameters())?;
        let mut decoder = context.decoder().video()?;
        decoder.set_time_base(stream.time_base());

        eprintln!(
            "[x11] x11grab 已打开 {} ({}x{} {:?})",
            config.display,
            decoder.width(),
            decoder.height(),
            decoder.format()
        );

        Ok(Self {
            input,
            stream_index,
            decoder,
        })
    }

    pub fn spec(&self) -> String {
        format!("x11grab stream={}", self.stream_index)
    }

    pub fn read_frame(&mut self, frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        for (stream, packet) in self.input.packets() {
            if stream.index() != self.stream_index {
                continue;
            }
            self.decoder.send_packet(&packet)?;
            match self.decoder.receive_frame(frame) {
                Ok(()) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Err(ffmpeg::Error::Eof)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_spec_monitor() {
        let cfg = CaptureConfig {
            target: CaptureTarget::Monitor(0),
            max_framerate: 30,
            display: ":0.0".into(),
        };
        assert!(capture_spec(&cfg).contains("x11grab"));
        assert!(capture_spec(&cfg).contains("display=:0.0"));
    }
}
