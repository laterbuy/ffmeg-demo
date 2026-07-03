//! 接口 1 示例：枚举所有可采集源（显示器 / 窗口）。
//!
//! ```powershell
//! cargo run --example 01_list_sources
//! ```
//!
//! ```bash
//! cargo run --example 01_list_sources -- --display :0
//! ```

use capture_encode::api::{format_classified, init, list_all, ListSourcesOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;

    let opts = ListSourcesOptions::new();
    #[cfg(target_os = "linux")]
    {
        for (i, arg) in std::env::args().enumerate() {
            if arg == "--display" {
                if let Some(d) = std::env::args().nth(i + 1) {
                    opts = opts.display(d);
                }
            }
        }
    }

    let sources = list_all(&opts)?;
    println!("{}", format_classified(&sources));
    Ok(())
}
