//! 接口 4 示例：Linux 音频采集（不编码）。
//!
//! ```bash
//! cargo run --example 04_audio_capture
//! cargo run --example 04_audio_capture -- --frames 50 --device default
//! ```

use capture_encode::api::{
    init, list_audio_backends, AudioCaptureOptions, AudioCapturer,
};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    let backends = list_audio_backends();
    if backends.is_empty() {
        #[cfg(target_os = "linux")]
        return Err(
            "FFmpeg 未编入 pulse/alsa，请运行 scripts/build-ffmpeg-linux.sh 重编".into(),
        );
        #[cfg(windows)]
        return Err("FFmpeg 未编入 dshow 音频采集".into());
        #[cfg(not(any(target_os = "linux", windows)))]
        return Err("不支持的平台".into());
    }
    eprintln!("可用音频采集后端: {}", backends.join(", "));

    let (device, frames, sample_rate, channels) = parse_args()?;
    eprintln!(
        "采集 device={device} 帧数={frames} rate={sample_rate}Hz ch={channels}"
    );

    let mut capturer = AudioCapturer::open(
        AudioCaptureOptions::new()
            .device(device)
            .sample_rate(sample_rate)
            .channels(channels),
    )?;

    #[cfg(any(target_os = "linux", windows))]
    eprintln!("使用后端: {}", capturer.backend_name());

    let mut frame = ffmpeg::frame::Audio::empty();
    let mut total_samples = 0usize;

    for i in 0..frames {
        capturer.read_frame(&mut frame)?;
        total_samples += frame.samples();
        if i == 0 || i % 20 == 0 {
            eprintln!(
                "[frame {i}] samples={} fmt={:?} rate={}Hz ch={} pts={:?}",
                frame.samples(),
                frame.format(),
                frame.rate(),
                frame.channels(),
                frame.pts()
            );
        }
    }

    eprintln!(
        "共采集 {} 帧，约 {} 采样点",
        capturer.frames_read(),
        total_samples
    );
    Ok(())
}

fn parse_args() -> Result<(String, u64, u32, u16), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut device = "default".to_string();
    let mut frames = 30u64;
    let mut sample_rate = 48_000u32;
    let mut channels = 2u16;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--device" | "-d" => {
                i += 1;
                device = args.get(i).ok_or("--device 需要参数")?.clone();
            }
            "--frames" | "-n" => {
                i += 1;
                frames = parse_u64(&args, i, "frames")?;
            }
            "--rate" | "-r" => {
                i += 1;
                sample_rate = parse_u64(&args, i, "rate")? as u32;
            }
            "--channels" | "-c" => {
                i += 1;
                channels = parse_u64(&args, i, "channels")? as u16;
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other if other.starts_with('-') => return Err(format!("未知参数: {other}")),
            _ => {}
        }
        i += 1;
    }

    Ok((device, frames, sample_rate, channels))
}

fn parse_u64(args: &[String], i: usize, name: &str) -> Result<u64, String> {
    args.get(i)
        .ok_or_else(|| format!("--{name} 需要参数"))?
        .parse()
        .map_err(|_| format!("--{name} 需要无符号整数"))
}

fn print_help() {
    eprintln!(
        r#"用法: 04_audio_capture [选项]

  -d, --device NAME   音频设备（默认 default）
  -n, --frames N      采集帧数（默认 30）
  -r, --rate HZ       采样率（默认 48000）
  -c, --channels N    声道数（默认 2）
"#
    );
}
