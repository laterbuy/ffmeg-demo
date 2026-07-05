fn main() {
    #[cfg(windows)]
    copy_ffmpeg_dlls();
}

#[cfg(windows)]
fn copy_ffmpeg_dlls() {
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let profile = env::var("PROFILE").unwrap();
    let ffmpeg_bin = manifest_dir.join("../../local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin");
    let target_profile_dir = resolve_target_profile_dir(&manifest_dir, &profile);

    if !ffmpeg_bin.is_dir() {
        println!(
            "cargo:warning=FFmpeg bin 目录不存在: {}",
            ffmpeg_bin.display()
        );
        return;
    }

    let _ = fs::create_dir_all(&target_profile_dir);

    for entry in fs::read_dir(&ffmpeg_bin).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("dll") {
            let dest = target_profile_dir.join(path.file_name().unwrap());
            fs::copy(&path, &dest).unwrap_or_else(|e| {
                panic!("复制 {} -> {} 失败: {e}", path.display(), dest.display())
            });
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }

    println!("cargo:rerun-if-changed={}", ffmpeg_bin.display());
    println!("cargo:rerun-if-changed={}", env!("CARGO_MANIFEST_DIR"));
}

/// 与 `ffmpeg-demo.exe` 同目录：`{workspace}/target/{profile}`。
#[cfg(windows)]
fn resolve_target_profile_dir(manifest_dir: &std::path::Path, profile: &str) -> std::path::PathBuf {
    use std::env;
    use std::path::PathBuf;

    if let Ok(dir) = env::var("CARGO_TARGET_DIR") {
        return PathBuf::from(dir).join(profile);
    }

    let workspace_root = manifest_dir
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| manifest_dir.join("../.."));
    workspace_root.join("target").join(profile)
}
