#![windows_subsystem = "windows"]
mod shell;
mod ui;
mod usb;
use pulse_panel::{
    display::render,
    live::Live,
    metrics::{Demo, Metrics},
    settings::Settings,
};
use std::io;
fn bitmap(name: &str, w: i32, h: i32, pixels: &[u8]) -> io::Result<()> {
    let mut bmp = b"BM".to_vec();
    for field in [
        54 + pixels.len() as i32,
        0,
        54,
        40,
        w,
        -h,
        (((pixels.len() as i32 / (w * h)) * 8) << 16) | 1,
        0,
        0,
        0,
        0,
        0,
        0,
    ] {
        bmp.extend(field.to_le_bytes());
    }
    bmp.extend(pixels);
    std::fs::create_dir_all("outputs")?;
    std::fs::write(format!("outputs/{name}.bmp"), bmp)
}
fn main() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--demo") => bitmap(
            "preview",
            960,
            360,
            &render(&Demo.sample(), Settings::default())?,
        ),
        Some("--snapshot") => {
            let mut live = Live::default();
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(110));
                live.sample();
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
            let s = live.sample();
            let pixels = render(&s, Settings::load())?;
            bitmap("live", 960, 360, &pixels)?;
            ui::snapshot(&pixels, s.cpu.temp.is_some())
        }
        _ => ui::run(),
    }
}
