//! 接口 5 示例：音频采集 + AAC 编码。
//!
//! ```bash
//! cargo run --example 05_audio_encode
//! cargo run --example 05_audio_encode -- -n 100 -o demo.aac
//! ```

use std::path::PathBuf;

use capture_encode::api::{
    init, list_aac_codecs, list_audio_backends, AacEncoder, AudioCaptureOptions,
    AudioCapturer, AudioEncodeOptions,
};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    eprintln!("可用 AAC 编码器: {}", list_aac_codecs().join(", "));
    let backends = list_audio_backends();
    if backends.is_empty() {
        return Err(
            "FFmpeg 未编入 pulse/alsa，请运行 scripts/build-ffmpeg-linux.sh 重编".into(),
        );
    }
    eprintln!("可用音频采集后端: {}", backends.join(", "));

    let (device, output, frames, sample_rate, channels) = parse_args()?;
    eprintln!(
        "采集 device={device} → {} ({} 帧, {}Hz, {}ch)",
        output.display(),
        frames,
        sample_rate,
        channels
    );

    // --- 接口 4：音频采集 ---
    let mut capturer = AudioCapturer::open(
        AudioCaptureOptions::new()
            .device(device)
            .sample_rate(sample_rate)
            .channels(channels),
    )?;
    let mut frame = ffmpeg::frame::Audio::empty();
    capturer.read_frame(&mut frame)?;

    // --- 接口 5：AAC 编码 ---
    let mut encoder = AacEncoder::open(AudioEncodeOptions::from_frame(&output, &frame))?;
    encoder.encode_frame(&mut frame)?;

    for _ in 1..frames {
        capturer.read_frame(&mut frame)?;
        encoder.encode_frame(&mut frame)?;
    }

    let codec_name = encoder.codec_name().to_string();
    let frames_read = capturer.frames_read();
    let out = output.display().to_string();
    encoder.finish()?;
    eprintln!(
        "完成：编码器={codec_name}，采集 {frames_read} 帧，输出 {out}"
    );
    Ok(())
}

fn parse_args() -> Result<(String, PathBuf, u64, u32, u16), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut device = "default".to_string();
    let mut frames = 60u64;
    let mut sample_rate = 48_000u32;
    let mut channels = 2u16;
    let mut output = PathBuf::from("output.aac");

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
            "--output" | "-o" => {
                i += 1;
                output = PathBuf::from(args.get(i).ok_or("--output 需要参数")?);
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

    Ok((device, output, frames, sample_rate, channels))
}

fn parse_u64(args: &[String], i: usize, name: &str) -> Result<u64, String> {
    args.get(i)
        .ok_or_else(|| format!("--{name} 需要参数"))?
        .parse()
        .map_err(|_| format!("--{name} 需要无符号整数"))
}

fn print_help() {
    eprintln!(
        r#"用法: 05_audio_encode [选项]

  -d, --device NAME   音频设备（默认 default）
  -n, --frames N      编码帧数（默认 60）
  -r, --rate HZ       采样率（默认 48000）
  -c, --channels N    声道数（默认 2）
  -o, --output PATH   输出 .aac（默认 output.aac）
"#
    );
}
