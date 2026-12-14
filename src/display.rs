// Win32 off-screen surface. Draw at 2x, then box-filter into packed BGR.
use crate::metrics::{Sensor, Snapshot};
use crate::settings::Settings;
mod music;
pub use music::{MusicRenderer, render_music};
use std::{ffi::c_void, io, ptr::null_mut};
type Handle = *mut c_void;
const S: i32 = 2;
const BG: u32 = 0x0b1016;
const FG: u32 = 0xf5f7fa;
const SOFT: u32 = 0x9aaabc;
const RULE: u32 = 0x26303a;
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(src: Handle) -> Handle;
    fn CreateDIBSection(
        dc: Handle,
        info: *const u32,
        usage: u32,
        bits: *mut Handle,
        map: Handle,
        offset: u32,
    ) -> Handle;
    fn SelectObject(dc: Handle, obj: Handle) -> Handle;
    fn DeleteObject(obj: Handle) -> i32;
    fn DeleteDC(dc: Handle) -> i32;
    fn SetBkMode(dc: Handle, mode: i32) -> i32;
    fn SetTextColor(dc: Handle, color: u32) -> u32;
    fn TextOutW(dc: Handle, x: i32, y: i32, text: *const u16, len: i32) -> i32;
    fn CreateFontW(
        h: i32,
        w: i32,
        e: i32,
        o: i32,
        weight: i32,
        i: u32,
        u: u32,
        s: u32,
        c: u32,
        a: u32,
        b: u32,
        q: u32,
        p: u32,
        name: *const u16,
    ) -> Handle;
    fn SetTextAlign(dc: Handle, align: u32) -> u32;
    fn GdiFlush() -> i32;
}
struct Canvas {
    dc: Handle,
    bmp: Handle,
    old: Handle,
    bits: *mut u32,
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
impl Canvas {
    fn new() -> io::Result<Self> {
        let mut bits = null_mut();
        let info = [40, 1920, (-720i32) as u32, 0x200001, 0, 0, 0, 0, 0, 0];
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let bmp = CreateDIBSection(dc, info.as_ptr(), 0, &mut bits, null_mut(), 0);
            if bmp.is_null() {
                let e = io::Error::last_os_error();
                DeleteDC(dc);
                return Err(e);
            }
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, 1);
            Ok(Self {
                dc,
                bmp,
                old,
                bits: bits.cast(),
            })
        }
    }
    fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, 1920 * 720)
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let p = self.pixels();
        for j in y * S..(y + h) * S {
            let i = (j * 1920 + x * S) as usize;
            p[i..i + (w * S) as usize].fill(c)
        }
    }
    fn text(&mut self, x: i32, y: i32, size: i32, weight: i32, c: u32, t: &str) {
        let name: Vec<_> = "Segoe UI\0".encode_utf16().collect();
        let buf: Vec<_> = t.encode_utf16().collect();
        unsafe {
            let font = CreateFontW(
                -size * S,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                name.as_ptr(),
            );
            let prev = SelectObject(self.dc, font);
            SetTextColor(self.dc, c.swap_bytes() >> 8);
            TextOutW(self.dc, x * S, y * S, buf.as_ptr(), buf.len() as i32);
            SelectObject(self.dc, prev);
            DeleteObject(font);
        }
    }
    fn chart(&mut self, x: i32, c: u32, v: &[u8]) {
        if v.len() < 2 {
            return;
        }
        let p = self.pixels();
        for j in 0..=600 {
            let t = j as f32 / 600. * (v.len() - 1) as f32;
            let k = (t as usize).min(v.len() - 2);
            let a = v[k] as f32;
            let b = v[k + 1] as f32;
            let y = 490 - ((a + (b - a) * (t - k as f32)) * 1.5) as i32;
            for r in y..500 {
                let alpha = ((500 - r) as f32 / 447.).min(0.32);
                let mut col = 0;
                for n in [0, 8, 16] {
                    let z = ((BG >> n) & 255) as f32;
                    col |= ((z + (((c >> n) & 255) as f32 - z) * alpha) as u32) << n;
                }
                p[(r * 1920 + x * S + j) as usize] = col;
            }
            for dx in -3..=3 {
                for dy in -3..=3 {
                    if dx * dx + dy * dy <= 9 {
                        p[((y + dy) * 1920 + x * S + j + dx) as usize] = c;
                    }
                }
            }
        }
    }
    fn sensor(&mut self, x: i32, name: &str, c: u32, m: &Sensor) {
        for i in 0..3 {
            self.rect(x + i * 7, 39 - i * 5, 4, 8 + i * 5, c);
        }
        self.text(x + 30, 21, 23, 700, FG, name);

        if m.temp.is_none() && m.load.is_some() {
            self.text(x - 5, 40, 105, 700, FG, &value(m.load));
            self.text(
                x + match m.load {
                    Some(0..=9) => 66,
                    Some(100) => 186,
                    _ => 127,
                },
                67,
                35,
                600,
                c,
                "%",
            );
            self.text(x + 188, 26, 14, 500, SOFT, "TEMP    -- °C");
        } else {
            self.text(x + 211, 27, 14, 600, SOFT, "LOAD");
            self.text(x + 254, 24, 17, 700, c, &format!("{}%", value(m.load)));
            self.text(x - 5, 40, 105, 700, FG, &value(m.temp));
            self.text(
                x + if m.temp.unwrap_or_default() >= 100 {
                    186
                } else {
                    127
                },
                67,
                35,
                600,
                c,
                "°C",
            );
        }
        for j in 0..3 {
            self.rect(x, 184 + j * 32, 301, 1, RULE);
        }
        self.chart(x, c, &m.history);
        self.text(x, 268, 14, 600, SOFT, "POWER");
        self.text(x + 151, 268, 14, 600, SOFT, "CLOCK");
        self.text(x, 285, 30, 600, FG, &format!("{} W", value(m.watts)));
        self.text(x + 151, 285, 28, 600, FG, &format!("{} MHz", value(m.mhz)));
    }
}
fn value<T: ToString>(v: Option<T>) -> String {
    v.map(|v| v.to_string()).unwrap_or_else(|| "--".into())
}
fn speed(v: f64) -> (String, &'static str) {
    let (n, unit) = if v >= 1e9 {
        (v / 1e9, "GB/s")
    } else if v >= 1e6 {
        (v / 1e6, "MB/s")
    } else {
        (v / 1e3, "KB/s")
    };
    let digits = if n == 0. || n >= 100. {
        0
    } else if n >= 10. {
        1
    } else {
        2
    };
    (format!("{n:.digits$}"), unit)
}
#[test]
fn rate_units() {
    assert_eq!(speed(820000.), ("820".into(), "KB/s"));
    assert_eq!(speed(32500000.), ("32.5".into(), "MB/s"));
    assert_eq!(speed(1260000.), ("1.26".into(), "MB/s"));
    assert_eq!(speed(1e9), ("1.00".into(), "GB/s"));
}
pub fn render(m: &Snapshot, options: Settings) -> io::Result<Vec<u8>> {
    let mut d = Canvas::new()?;
    d.pixels().fill(BG);
    for x in [357, 714] {
        d.rect(x, 30, 1, 300, RULE);
    }
    let (a, b) = options.colors();
    d.sensor(28, "CPU", a, &m.cpu);
    d.sensor(385, "GPU", b, &m.gpu);
    if let Some(f) = m.fps {
        d.text(
            739,
            10,
            if f.current >= 1000 { 49 } else { 65 },
            700,
            FG,
            &f.current.to_string(),
        );
        d.text(870, 39, 24, 700, b, "FPS");
        d.text(742, 88, 14, 600, SOFT, "AVG");
        d.text(837, 88, 14, 600, SOFT, "1% LOW");
        d.text(741, 103, 29, 600, FG, &f.average.to_string());
        d.text(836, 103, 29, 600, FG, &value(f.low));
    } else {
        d.text(742, 29, 17, 600, SOFT, &m.date);
        d.text(738, 51, 68, 700, FG, &m.clock);
    }
    d.rect(742, 151, 189, 1, RULE);
    d.text(742, 162, 15, 600, SOFT, "MEMORY");
    let (used, total) = m.memory_gb;
    let fraction = (used / total).clamp(0., 1.);
    let percent = (fraction * 100.).round();
    d.text(
        741,
        179,
        if used >= 100. { 23 } else { 30 },
        600,
        FG,
        &format!("{used:.1}"),
    );
    for i in 0..27 {
        d.rect(
            742 + i * 7,
            223,
            5,
            10,
            if (i as f32) < (fraction * 27.).round() {
                0xd3e0ef
            } else {
                RULE
            },
        );
    }
    d.rect(742, 251, 189, 1, RULE);
    let right = |d: &mut Canvas, y, size, weight, color, s: &str| unsafe {
        let prev = SetTextAlign(d.dc, 2);
        d.text(931, y, size, weight, color, s);
        SetTextAlign(d.dc, prev);
    };
    right(&mut d, 160, 17, 700, FG, &format!("{percent:.0}%"));
    right(&mut d, 190, 18, 600, SOFT, &format!("/ {total:.0} GB"));
    for (y, dir, color, rate) in [
        (266, 1, b, m.network.map(|v| v.0)),
        (302, -1, a, m.network.map(|v| v.1)),
    ] {
        d.rect(750, y + 6, 2, 17, color);
        for i in 0..8 {
            let tip = y + 13 + dir * (8 - i);
            d.rect(750 - i, tip, 2, 3, color);
            d.rect(750 + i, tip, 2, 3, color);
        }
        let (n, unit) = rate.map(speed).unwrap_or(("--".into(), ""));
        d.text(774, y - 3, 25, 600, FG, &n);
        right(&mut d, y + 4, 17, 600, SOFT, unit);
    }
    finish(d, options)
}
fn finish(mut d: Canvas, options: Settings) -> io::Result<Vec<u8>> {
    let mut out = vec![0; 960 * 360 * 3];
    pack(&mut d, options, &mut out, (0, 0));
    Ok(out)
}

// Box filter the changed rectangle from (left, top) to the bottom right.
// Write directly in display order so flipping doesn't need a second pass.
fn pack(d: &mut Canvas, options: Settings, out: &mut [u8], (left, top): (usize, usize)) {
    let brightness = u32::from(options.brightness);
    for (y, rows) in d.pixels().chunks_exact(1920 * 2).enumerate().skip(top) {
        let (a, b) = rows.split_at(1920);
        let dst_y = if options.flip { 359 - y } else { y };
        let dst = &mut out[dst_y * 2880..(dst_y + 1) * 2880];
        for x in left..960 {
            let i = x * 2;
            let j = if options.flip { 959 - x } else { x } * 3;
            for (channel, byte) in dst[j..j + 3].iter_mut().enumerate() {
                let extract = |v: u32| (v >> (channel * 8)) & 255;
                let sum = extract(a[i]) + extract(a[i + 1]) + extract(b[i]) + extract(b[i + 1]);
                *byte = (sum * brightness / 400) as u8;
            }
        }
    }
}

#[test]
fn rotation_brightness() {
    use crate::metrics::{Demo, Metrics};
    let normal = render(&Demo.sample(), Settings::default()).unwrap();
    let flipped = render(
        &Demo.sample(),
        Settings {
            flip: true,
            brightness: 50,
            theme: 0,
        },
    )
    .unwrap();
    for (a, b) in normal.chunks_exact(3).zip(flipped.rchunks_exact(3)) {
        for n in 0..3 {
            assert_eq!(a[n] / 2, b[n]);
        }
    }
}
