#![windows_subsystem = "windows"]
mod shell;
mod touch;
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
        Some(mode @ ("--fps" | "--monitors")) => {
            let pid = std::env::args()
                .nth(2)
                .and_then(|p| p.parse().ok())
                .ok_or(io::ErrorKind::InvalidInput)?;
            pulse_panel::game::run(pid, || {
                if mode == "--monitors" {
                    // A missing sensor must not disable game detection.
                    let _ = shell::spawn_sensor(pid);
                }
            })
        }
        Some("--demo") => {
            let mut song = pulse_panel::music::Page::demo();
            song.position = 91600;
            bitmap(
                "music",
                960,
                360,
                &pulse_panel::display::render_music(&song, "21:36", Settings::default())?,
            )?;
            let mut game = Demo.sample();
            game.fps = Some(pulse_panel::metrics::Fps {
                current: 144,
                average: 138,
                low: Some(96),
            });
            game.network = Some((1_260_000., 146_000.));
            bitmap("game", 960, 360, &render(&game, Settings::default())?)?;
            bitmap(
                "preview",
                960,
                360,
                &render(&Demo.sample(), Settings::default())?,
            )
        }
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
