use anyhow::{Context, Result, ensure};
use chrono::{Local, TimeZone};
use clap::{Parser, Subcommand};
use opentrcc_core::{BgraFrame, SensorSnapshot, data_directory};
use opentrcc_protocol::{DeviceProfile, assemble_frame};
use opentrcc_runtime::{ThemeEntry, ThemeLibrary, connect, migrate, resource_root};
use serde_json::json;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    version,
    about = "OpenTRCC Rust 诊断工具。只有 handshake、bench --push 和 pattern --push 会打开 HID。"
)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// 列出匹配的 HID 接口，不打开设备
    List,
    /// 检查资源、配置和可用主题，不访问设备
    Doctor,
    /// 打开设备并发送一次握手
    Handshake,
    /// 生成方向与色彩测试图
    Pattern {
        #[arg(long, default_value = "pattern.png")]
        png: PathBuf,
        #[arg(long)]
        push: bool,
    },
    /// 读取系统和 AMD 传感器
    Sensors {
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u64).range(1..=86400))]
        seconds: u64,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        system_only: bool,
    },
    /// 用固定时间和传感器示例渲染 JSON 或主题 ID
    Render {
        theme: String,
        #[arg(long)]
        png: PathBuf,
        #[arg(long, default_value_t = 0)]
        ms: u64,
        #[arg(long)]
        packet: Option<PathBuf>,
    },
    /// 测试渲染、编码，只有显式传入 --push 才推送
    Bench {
        #[arg(long, default_value = "aurora-320x240")]
        theme: String,
        #[arg(long,default_value_t=200,value_parser=clap::value_parser!(u32).range(1..=2000000))]
        frames: u32,
        /// 在离线测量前预热渲染器，不对设备发送额外帧
        #[arg(long, default_value_t=0, value_parser=clap::value_parser!(u32).range(0..=10000), conflicts_with_all=["push", "pace"])]
        warmup: u32,
        #[arg(long)]
        push: bool,
        #[arg(long)]
        pace: bool,
    },
    /// 重放 PresentMon 2.6 CSV，时间单位为 QPC ticks
    FpsReplay {
        csv: PathBuf,
        #[arg(long,default_value_t=10_000_000,value_parser=clap::value_parser!(i64).range(1..=10000000000))]
        freq: i64,
        #[arg(long)]
        pid: Option<i32>,
        #[arg(long)]
        process: Option<String>,
    },
    /// 从旧版 themes 目录导入到独立数据目录
    Migrate {
        source: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    /// 用 Windows Media Foundation 将视频转成 JPEG 帧序列
    ImportVideo {
        file: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
}
fn library() -> ThemeLibrary {
    ThemeLibrary::new(data_directory().join("themes"), resource_root().join("themes"))
}
fn entry(input: &str) -> Result<ThemeEntry> {
    let path = Path::new(input);
    if path.is_file() {
        return ThemeEntry::open(path);
    }
    library()
        .find(input)
        .cloned()
        .context("未找到主题，请提供 ID 或 JSON 路径")
}
fn sample() -> SensorSnapshot {
    SensorSnapshot::sample(Local.with_ymd_and_hms(2026, 1, 15, 16, 28, 32).single().unwrap())
}
fn save_png(path: &Path, frame: &BgraFrame) -> Result<()> {
    image::save_buffer_with_format(
        path,
        &frame.to_rgba(),
        frame.width,
        frame.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    Ok(())
}
fn pattern() -> BgraFrame {
    let mut image = BgraFrame::new(320, 240).unwrap();
    let bars = [
        [255, 255, 255],
        [0, 255, 255],
        [255, 255, 0],
        [0, 255, 0],
        [255, 0, 255],
        [0, 0, 255],
        [255, 0, 0],
        [0, 0, 0],
    ];
    for (idx, p) in image.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = idx % 320;
        let y = idx / 320;
        let [b, g, r] = if x < 24 && y < 24 {
            [0, 0, 255]
        } else if y < 180 {
            bars[x / 40]
        } else {
            [(x * 255 / 319) as u8; 3]
        };
        p.copy_from_slice(&[b, g, r, 255]);
    }
    image
}
fn replay(csv: &Path, freq: i64, pid: Option<i32>, process: Option<&str>) -> Result<serde_json::Value> {
    let mut parser = opentrcc_fps::PresentMonCsvParser::new();
    let mut tracker = opentrcc_fps::FrameRateTracker::new(freq);
    let (mut count, mut now, mut first, mut last_measure) = (0u64, 0i64, 0i32, 0i64);
    for line in BufReader::new(File::open(csv)?).lines() {
        let line = line?;
        if parser.try_read_header(&line) {
            continue;
        }
        if let Some(frame) = parser.try_parse(&line) {
            if frame.generated || frame.present_qpc <= 0 {
                continue;
            }
            count += 1;
            now = now.max(frame.present_qpc);
            if first == 0 {
                first = frame.process_id
            }
            tracker.add(&frame);
            if count == 1 || now - last_measure >= freq / 2 {
                tracker.measure(now, pid.unwrap_or(first), process);
                last_measure = now;
            }
        }
    }
    ensure!(parser.has_present_qpc() && count > 0, "没有可用的 QPC 帧记录");
    let result = tracker.measure(now, pid.unwrap_or(first), process);
    Ok(
        json!({"frames":count,"current":result.current,"low1":result.low_1,"process":result.application,"displays":result.displays,"reason":result.unavailable_reason}),
    )
}
fn main() -> Result<()> {
    let result = match Cli::parse().action {
        Action::List => json!({"hid":opentrcc_devices::enumerate_hid_paths()?}),
        Action::Doctor => {
            let lib = library();
            let root = resource_root();
            let settings = opentrcc_runtime::load_settings(&data_directory())?;
            json!({"version":env!("CARGO_PKG_VERSION"),"data":data_directory(),"root":root,"presentmon":root.join("third_party/presentmon/PresentMon.exe").is_file(),"pawnio_module":root.join("third_party/pawnio/AMDFamily17.bin").is_file(),"active":lib.active(&settings).doc.id,"themes":lib.entries.iter().map(|e|&e.doc.id).collect::<Vec<_>>(),"errors":lib.errors})
        }
        Action::Handshake => serde_json::to_value(&connect()?.profile)?,
        Action::Pattern { png, push } => {
            let frame = pattern();
            save_png(&png, &frame)?;
            if push {
                connect()?.present(Some(&frame), Instant::now())?;
            }
            json!({"png":png,"pushed":push})
        }
        Action::Sensors {
            seconds,
            json,
            system_only,
        } => {
            let mut manager = opentrcc_sensors::SensorManager::new(
                Some(&resource_root().join("third_party/pawnio/AMDFamily17.bin")),
                None,
                !system_only,
            );
            manager.sample();
            for _ in 0..seconds {
                std::thread::sleep(Duration::from_secs(1));
                let snap = manager.sample();
                if json {
                    println!(
                        "{}",
                        json!({"timestamp":snap.timestamp,"gpu":manager.gpu_name(),"sources":manager.statuses(),"values":snap.values,"unavailable":snap.unavailable})
                    );
                } else {
                    for d in manager.descriptors() {
                        println!(
                            "{:<24} {} {}",
                            d.id,
                            snap.find(&d.id)
                                .map(|v| v.display(""))
                                .unwrap_or_else(|| "—".into()),
                            d.unit
                        )
                    }
                    for s in manager.statuses() {
                        if let Some(reason) = s.reason {
                            eprintln!("{} · {reason}", s.name)
                        }
                    }
                }
            }
            return Ok(());
        }
        Action::Render {
            theme,
            png,
            ms,
            packet,
        } => {
            let e = entry(&theme)?;
            let (mut renderer, animated) = e.renderer()?;
            let frame = renderer.render(&e.doc, &sample(), Duration::from_millis(ms))?;
            save_png(&png, &frame)?;
            if let Some(path) = packet {
                let mut wire = vec![];
                assemble_frame(
                    &DeviceProfile::default(),
                    &frame.pixels,
                    frame.width as usize,
                    frame.height as usize,
                    &mut wire,
                )
                .map_err(anyhow::Error::msg)?;
                std::fs::write(path, wire)?;
            }
            json!({"theme":e.doc.id,"png":png,"animated":animated,"width":frame.width,"height":frame.height})
        }
        Action::Bench {
            theme,
            frames,
            warmup,
            push,
            pace,
        } => {
            let e = entry(&theme)?;
            let (mut renderer, _) = e.renderer()?;
            let sample = sample();
            let profile = DeviceProfile::default();
            let mut wire = vec![];
            let mut device = if push { Some(connect()?) } else { None };
            let mut timings = Vec::with_capacity(frames as usize);
            let mut sent = 0;
            for _ in 0..warmup {
                let frame = renderer.render(&e.doc, &sample, Duration::ZERO)?;
                assemble_frame(
                    &profile,
                    &frame.pixels,
                    frame.width as usize,
                    frame.height as usize,
                    &mut wire,
                )
                .map_err(anyhow::Error::msg)?;
            }
            let start = Instant::now();
            for i in 0..frames {
                let elapsed = Duration::from_millis(u64::from(i) * 50);
                if pace || push {
                    std::thread::sleep(elapsed.saturating_sub(start.elapsed()));
                }
                let t = Instant::now();
                let frame = renderer.render(&e.doc, &sample, elapsed)?;
                if let Some(device) = device.as_mut() {
                    sent += u32::from(device.present(Some(&frame), Instant::now())?);
                } else {
                    assemble_frame(
                        &profile,
                        &frame.pixels,
                        frame.width as usize,
                        frame.height as usize,
                        &mut wire,
                    )
                    .map_err(anyhow::Error::msg)?;
                }
                timings.push(t.elapsed().as_secs_f64() * 1000.);
            }
            let wall = start.elapsed().as_secs_f64();
            timings.sort_by(f64::total_cmp);
            json!({"theme":e.doc.id,"frames":frames,"warmup":warmup,"sent":sent,"elapsed_s":wall,"mean_ms":timings.iter().sum::<f64>()/f64::from(frames),"p95_ms":timings[(frames as usize*95).div_ceil(100)-1],"packet_bytes":wire.len(),"push":push})
        }
        Action::FpsReplay {
            csv,
            freq,
            pid,
            process,
        } => replay(&csv, freq, pid, process.as_deref())?,
        Action::Migrate { source, dry_run } => {
            let report = migrate(&source, &data_directory().join("themes"), dry_run)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            ensure!(report.errors.is_empty(), "部分主题未导入");
            return Ok(());
        }
        Action::ImportVideo { file, output } => {
            json!({"meta":opentrcc_media::import_video_sequence(&file,&output.unwrap_or_else(||data_directory().join("themes")),Default::default())?})
        }
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
