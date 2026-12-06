//! Windows 安装包入口：首次运行时播种数据，启动本机服务并打开浏览器。

use std::env;
use std::fs;
use std::io::{self, IsTerminal};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use train_host::data::{state_root, update_cache_dir};

const DEFAULT_PORT: u16 = 8766;
const TIMETABLE_FILE: &str = "列车时刻表.txt";

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("驿转启动失败：{error:#}");
            if io::stdin().is_terminal() {
                eprintln!();
                eprintln!("按回车退出。");
                let mut line = String::new();
                let _ = io::stdin().read_line(&mut line);
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<u8> {
    let install_dir = env::current_exe()
        .context("无法确定安装目录")?
        .parent()
        .context("无法确定安装目录")?
        .to_path_buf();
    let server = install_dir.join("yizhuan-server.exe");
    if !server.is_file() {
        bail!("安装目录缺少 yizhuan-server.exe：{}", install_dir.display());
    }

    let data_dir = state_root().join("data");
    let www_dir = install_dir.join("www");
    let cache_dir = update_cache_dir();
    fs::create_dir_all(&data_dir)?;
    fs::create_dir_all(&cache_dir)?;

    if !data_dir.join(TIMETABLE_FILE).is_file() {
        seed_data(&install_dir.join("data").join("base"), &data_dir)?;
    }

    let port = env::var("TRAIN_WEB_PORT")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let url = format!("http://127.0.0.1:{port}/");

    println!("驿转正在启动：{url}");
    println!("数据目录：{}", data_dir.display());
    println!("关闭此窗口会停止服务。");

    let mut child = Command::new(&server)
        .env("TRAIN_DATA_DIR", &data_dir)
        .env("TRAIN_WWW_DIR", &www_dir)
        .env("TRAIN_UPDATE_CACHE", &cache_dir)
        .env(
            "TRAIN_WEB_HOST",
            env::var("TRAIN_WEB_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        )
        .env("TRAIN_WEB_PORT", port.to_string())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| format!("无法启动 {}", server.display()))?;

    if wait_for_server(&mut child, port, Duration::from_secs(30)) {
        open_browser(&url);
    } else {
        eprintln!("服务没有在 30 秒内开始监听，请查看上面的错误输出。");
    }

    let status = child.wait()?;
    Ok(status.code().unwrap_or(1).clamp(0, 255) as u8)
}

fn seed_data(source: &Path, target: &Path) -> Result<()> {
    if !source.is_dir() {
        println!(
            "未找到安装包种子目录 {}，首次启动后请在“数据更新/设置”中配置数据源",
            source.display()
        );
        return Ok(());
    }
    let mut copied = 0usize;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("snapshots.db") {
            continue;
        }
        fs::copy(entry.path(), target.join(&name))?;
        copied += 1;
    }
    if copied > 0 {
        println!("已播种 {copied} 个公开数据文件到 {}", target.display());
    }
    if !target.join(TIMETABLE_FILE).is_file() {
        println!(
            "尚无{}，首次启动后请在“数据更新/设置”中配置数据源并更新",
            TIMETABLE_FILE
        );
    }
    Ok(())
}

fn wait_for_server(child: &mut Child, port: u16, timeout: Duration) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return false;
        }
        if TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

#[cfg(windows)]
fn open_browser(url: &str) {
    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
}

#[cfg(target_os = "macos")]
fn open_browser(url: &str) {
    let _ = Command::new("open").arg(url).spawn();
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_browser(url: &str) {
    let _ = Command::new("xdg-open").arg(url).spawn();
}
