use pulse_panel::protocol::contact;
use std::sync::mpsc;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
pub const PRESS: u32 = WM_APP + 22;
pub struct Listener {
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub fn listen(hwnd: usize) -> Listener {
    let (tx, stop) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let Ok(hid) = crate::usb::Hid::device(true) else {
            return;
        };
        let mut touch = Touch::default();
        let mut buf = [0u8; 65];
        while stop.try_recv() == Err(mpsc::TryRecvError::Empty) {
            let Some(n) = hid.report(&mut buf, &stop) else {
                break;
            };
            if let Some((x, y)) = touch.point(&buf[..n]) {
                unsafe {
                    PostMessageW(hwnd as _, PRESS, x as usize, y as isize);
                }
            }
        }
    });
    Listener {
        stop: tx,
        thread: Some(thread),
    }
}
#[derive(Default)]
pub struct Touch {
    down: bool,
}
impl Touch {
    fn point(&mut self, report: &[u8]) -> Option<(i32, i32)> {
        let (pressed, _, x, y) = contact(report)?;
        let previous = std::mem::replace(&mut self.down, pressed);
        if previous || !pressed {
            return None;
        }
        // Inverse of the landscape-to-panel rotation in Stream::submit.
        Some((
            (i32::from(y) * 960 / 4096).min(959),
            359 - (i32::from(x) * 360 / 4096).min(359),
        ))
    }
}
#[test]
#[ignore = "interactive VK03 corner check"]
fn corner_check() {
    let hid = crate::usb::Hid::device(true).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(35));
        drop(tx)
    });
    let mut buf = [0u8; 65];
    let mut touch = Touch::default();
    while let Some(n) = hid.report(&mut buf, &rx) {
        if let Some(point) = touch.point(&buf[..n]) {
            eprintln!("raw {:?}, landscape {:?}", contact(&buf[..n]), point);
            return;
        }
    }
    panic!("no press")
}
#[test]
fn single_press() {
    let mut touch = Touch::default();
    let mut data = [0u8; 32];
    data[..7].copy_from_slice(&[1, 1, 1, 102, 2, 128, 2]);
    assert_eq!(touch.point(&data), Some((150, 306)));
    assert_eq!(touch.point(&data), None);
    data[1] = 0;
    assert_eq!(touch.point(&data), None);
}
