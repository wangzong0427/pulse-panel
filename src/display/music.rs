use super::{Canvas, FG, Settings, finish, pack};
use crate::music::Page;
use std::{io, sync::Arc};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
const MINT: u32 = 0x61ebcd;
const WARM: u32 = 0xfffaf4;
fn blend(a: u32, b: u32, alpha: u32) -> u32 {
    let mut rgb = 0;
    for n in [0, 8, 16] {
        rgb |= ((((a >> n) & 255) * (256 - alpha) + ((b >> n) & 255) * alpha) >> 8) << n
    }
    rgb
}
fn sunset(x: i32, y: i32) -> u32 {
    let dx = x - 253;
    let dy = y - 224;
    if y < 284 {
        if dx * dx + dy * dy < 44 * 44 {
            return 0xffefba;
        }
        let sky = if y < 166 {
            blend(0x182a4c, 0xbd7382, y as u32 * 256 / 166)
        } else {
            blend(0xbd7382, 0xffbe73, (y - 166) as u32 * 256 / 118)
        };
        if y > 282 - (dx.abs() - 60).max(0) / 3 - (x as f32 * 0.057).sin().mul_add(7., 0.) as i32 {
            return 0x49374c;
        }
        return sky;
    }
    let hash = ((x / 9 + y * 1543) as u32).wrapping_mul(2654435761) >> 24;
    if dx.abs() < ((hash % 60) as i32) && hash > 158 {
        return 0xffc286;
    }
    blend(
        0xc57b72,
        0x102336,
        ((y - 284) as u32 + hash / 5).min(176) * 256 / 176,
    )
}
fn backdrop(d: &mut Canvas, p: &Page) {
    let pixels = d.pixels();
    let art = &p.cover;
    let has = art.len() == 460 * 460 * 4;
    let tint = if has {
        let mut sum = [0u32; 3];
        for px in art.chunks_exact(4).step_by(211) {
            for i in 0..3 {
                sum[i] += px[i] as u32
            }
        }
        (sum[0] / 1003) | ((sum[1] / 1003) << 8) | ((sum[2] / 1003) << 16)
    } else {
        0xce7964
    };
    let sky: [u32; 1920] =
        std::array::from_fn(|x| blend(0x101922, tint, 1700usize.saturating_sub(x) as u32 / 14));
    for row in pixels.chunks_exact_mut(1920) {
        row.copy_from_slice(&sky)
    }
    for y in 48..508 {
        for x in 70..530 {
            let (u, v) = (x - 70, y - 48);
            let dx = u - u.clamp(26, 433);
            let dy = v - v.clamp(26, 433);
            if dx * dx + dy * dy > 26 * 26 {
                continue;
            }
            let color = {
                if has {
                    let i = ((v * 460 + u) * 4) as usize;
                    u32::from_le_bytes([art[i], art[i + 1], art[i + 2], 0])
                } else {
                    sunset(u, v)
                }
            };
            pixels[(y * 1920 + x) as usize] = color;
        }
    }
    for y in -54i32..=54 {
        for x in -54i32..=54 {
            if x * x + y * y <= 54 * 54 {
                let ink = if p.playing {
                    (5..=16).contains(&x.abs()) && y.abs() < 21
                } else {
                    (-13..=23).contains(&x) && 2 * y.abs() <= 23 - x
                };
                pixels[((610 + y) * 1920 + 300 + x) as usize] = if ink { 0x151925 } else { WARM };
            }
            for (cx, dir) in [(140, -1), (460, 1)] {
                let u = x * dir;
                if ((-18..=13).contains(&u) && y.abs() * 3 <= (13 - u) * 2)
                    || ((14..=21).contains(&u) && y.abs() <= 20)
                {
                    pixels[((610 + y) * 1920 + cx + x) as usize] = WARM;
                }
            }
        }
    }
}
fn label(d: &Canvas, area: [i32; 3], size: i32, weight: i32, color: u32, t: &str) {
    let [x, y, width] = area;
    let mut buf: Vec<_> = t.encode_utf16().take(1024).collect();
    if buf.is_empty() {
        return;
    }
    let mut rect = RECT {
        left: x * 2,
        top: (y - 40) * 2,
        right: (x + width) * 2,
        bottom: (y + 40) * 2,
    };
    unsafe {
        let font = CreateFontW(
            -size * 2,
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
            windows_sys::core::w!("Microsoft YaHei UI"),
        );
        let prev = SelectObject(d.dc, font);
        SetTextColor(d.dc, color.swap_bytes() >> 8);
        DrawTextW(
            d.dc,
            buf.as_mut_ptr(),
            buf.len() as i32,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(d.dc, prev);
        DeleteObject(font);
    }
}
fn lyric_row(d: &Canvas, text: &str, slot: f32, progress: Option<(usize, usize, f32)>, sung: bool) {
    let distance = slot.abs();
    if text.is_empty() || distance >= 1.55 {
        return;
    }
    let focus = (1. - distance).max(0.);
    let fade = ((1.55 - distance) / 0.55).clamp(0., 1.);
    let dim = blend(0x201f24, 0xbdb8bd, (fade * 256.) as u32);
    let base = blend(dim, WARM, (focus * 256.) as u32);
    let active = blend(dim, MINT, (focus * 256.) as u32);
    let y = 358 + (slot * 134.).round() as i32;
    let text: Vec<_> = text.encode_utf16().collect();
    let len = text.len() as i32;
    let target = (1224.
        / text
            .iter()
            .map(|&u| if u < 128 { 0.54 } else { 1.0 })
            .sum::<f32>())
    .clamp(62., 96.);
    let size = (56. + (target - 56.) * focus).round() as i32;
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            if focus > 0.35 { 700 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            windows_sys::core::w!("Microsoft YaHei UI"),
        );
        let prev = SelectObject(d.dc, font);
        let measure = |n: usize| {
            let mut s = windows_sys::Win32::Foundation::SIZE::default();
            if n > 0 {
                GetTextExtentPoint32W(d.dc, text.as_ptr(), n.min(text.len()) as i32, &mut s);
            }
            s
        };
        let bounds = measure(text.len());
        let filled = if sung {
            bounds.cx
        } else if let Some((start, end, f)) = progress {
            let left = measure(start).cx;
            let right = if end == text.len() {
                bounds.cx
            } else {
                measure(end).cx
            };
            left + ((right - left) as f32 * f).round() as i32
        } else {
            0
        };
        // Keep the moving edge visible on lines wider than the lyric area.
        let pan = (filled - 850).clamp(0, (bounds.cx - 1240).max(0));
        let x = 624 - pan;
        let edge = (x + filled).clamp(624, 1868);
        for (left, right, color) in [(624, edge, active), (edge, 1868, base)] {
            if left >= right {
                continue;
            }
            let clip = RECT {
                left,
                right,
                top: 148,
                bottom: 566,
            };
            SetTextColor(d.dc, color.swap_bytes() >> 8);
            ExtTextOutW(
                d.dc,
                x,
                y - bounds.cy / 2,
                ETO_CLIPPED,
                &clip,
                text.as_ptr(),
                len as u32,
                std::ptr::null(),
            );
        }
        SelectObject(d.dc, prev);
        DeleteObject(font);
    }
}
fn lyric_area(d: &Canvas, p: &Page) {
    if p.lyrics.lines.is_empty() {
        let title = if p.title.is_empty() {
            "QQ音乐"
        } else {
            &p.title
        };
        let status = if p.loading {
            "正在匹配歌词…"
        } else if p.title.is_empty() {
            "等待播放器提供歌曲信息"
        } else {
            "暂无同步歌词"
        };
        label(d, [312, 179, 624], 42, 700, WARM, title);
        label(d, [312, 246, 620], 28, 400, 0xcac3c7, status);
        return;
    }
    let m = p.lyrics.motion(p.lyric_position(), p.duration);
    let center = m.index as isize - 1;
    for diff in -2..=2 {
        let i = center + diff;
        let slot = diff as f32 + m.shift;
        let line = if i == -1 && center <= 0 {
            "♪"
        } else if let Some((_, line)) = p.lyrics.lines.get(i as usize) {
            line
        } else {
            continue;
        };
        let progress = (diff == 0).then_some((m.from, m.to, m.fill));
        lyric_row(d, line, slot, progress, diff < 0)
    }
}
fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}", ms / 60000, ms / 1000 % 60)
}
pub fn render_music(p: &Page, clock: &str, options: Settings) -> io::Result<Vec<u8>> {
    let mut d = Canvas::new()?;
    draw_static(&mut d, p, clock);
    draw_progress(&mut d, p);
    finish(d, options)
}

fn draw_static(d: &mut Canvas, p: &Page, clock: &str) {
    backdrop(d, p);
    for (i, h) in [10, 20, 28, 16, 22].into_iter().enumerate() {
        let h = if p.playing { h } else { 4 };
        d.rect(312 + i as i32 * 6, 45 - h / 2, 4, h, MINT);
    }
    label(
        d,
        [352, 45, 101],
        21,
        700,
        MINT,
        if p.playing { "QQ音乐" } else { "已暂停" },
    );
    let name = if p.artist.is_empty() {
        p.title.clone()
    } else {
        format!("{}   /   {}", p.title, p.artist)
    };
    label(d, [466, 45, 309], 24, 600, FG, &name);
    label(d, [789, 45, 60], 17, 600, 0xaabdbd, p.lyrics.timing());
    label(d, [858, 45, 90], 23, 600, FG, clock);
}

fn draw_progress(d: &mut Canvas, p: &Page) {
    lyric_area(d, p);
    label(
        d,
        [312, 311, 80],
        18,
        500,
        FG,
        &format!(
            "{}{}",
            if p.estimated { "≈" } else { "" },
            stamp(p.position)
        ),
    );
    let total = if p.duration > 0 {
        stamp(p.duration)
    } else {
        "--:--".into()
    };
    label(d, [877, 311, 78], 18, 500, FG, &total);
    d.rect(393, 310, 464, 4, 0x494650);
    if p.duration > 0 {
        let w = p.progress_pixels();
        d.rect(393, 310, w, 4, MINT);
        for y in -5..=5 {
            let r = ((25 - y * y) as f32).sqrt() as i32;
            d.rect(393 + w - r, 312 + y, 2 * r + 1, 1, MINT)
        }
    }
}

// The cover and controls end before x=312. Below the header (y=74)
// the only background under the lyrics and timeline is the horizontal gradient.
const PROGRESS_ORIGIN: (usize, usize) = (312, 74);

#[derive(Default)]
pub struct MusicRenderer(Option<CachedPage>);
struct CachedPage {
    canvas: Canvas,
    frame: Vec<u8>,
    page: Page,
    clock: String,
    options: Settings,
}
impl MusicRenderer {
    pub fn render(&mut self, p: &Page, clock: &str, options: Settings) -> io::Result<&[u8]> {
        let full = self.0.as_ref().is_none_or(|c| {
            c.clock != clock
                || c.options != options
                || c.page.title != p.title
                || c.page.artist != p.artist
                || c.page.playing != p.playing
                || !Arc::ptr_eq(&c.page.cover, &p.cover)
                || !Arc::ptr_eq(&c.page.lyrics, &p.lyrics)
        });
        let c = match &mut self.0 {
            Some(c) => c,
            slot @ None => slot.insert(CachedPage {
                canvas: Canvas::new()?,
                frame: vec![0; 960 * 360 * 3],
                page: Page::default(),
                clock: String::new(),
                options,
            }),
        };
        if full {
            draw_static(&mut c.canvas, p, clock);
            clock.clone_into(&mut c.clock);
            c.options = options;
            c.page = p.clone();
        } else {
            if c.page.same_frame(p) {
                return Ok(&c.frame);
            }
            let (left, top) = PROGRESS_ORIGIN;
            let (gradient, rows) = c.canvas.pixels().split_at_mut(1920);
            for row in rows.chunks_exact_mut(1920).skip(top * 2 - 1) {
                row[left * 2..].copy_from_slice(&gradient[left * 2..]);
            }
            c.page.position = p.position;
            c.page.duration = p.duration;
            c.page.estimated = p.estimated;
            c.page.loading = p.loading;
        }
        draw_progress(&mut c.canvas, p);
        pack(
            &mut c.canvas,
            options,
            &mut c.frame,
            if full { (0, 0) } else { PROGRESS_ORIGIN },
        );
        Ok(&c.frame)
    }
}

#[test]
fn cache_preserves_pixels_through_transitions() {
    let mut renderer = MusicRenderer::default();
    let mut p = Page::demo();
    let mut settings = Settings::default();
    let mut clock = "23:59";
    for (i, position) in [
        87750, 87950, 88100, 88100, 91300, 95200, 95900, 96200, 97000, 97050, 98000, 0, 50, 100,
        150, 200,
    ]
    .into_iter()
    .enumerate()
    {
        p.position = position;
        match i {
            4 => p.cover = vec![130; 460 * 460 * 4].into(),
            5 => settings.flip = true,
            7 => settings.brightness = 47,
            8 => clock = "00:00",
            9 => p.playing = false,
            10 => p.playing = true,
            11 => {
                p.title = "另一首歌".into();
                p.artist.clear();
                p.lyrics = Arc::default();
                p.loading = true;
            }
            12 => p.loading = false,
            13 => p.duration = 0,
            14 => p.estimated = true,
            15 => p.cover = Arc::default(),
            _ => {}
        }
        let expected = render_music(&p, clock, settings).unwrap();
        let actual = renderer.render(&p, clock, settings).unwrap();
        assert!(actual == expected, "frame {i} differs from full redraw");
    }
}
#[test]
fn sweep_pixels() {
    let mut song = Page::demo();
    let mut count = 0;
    for ms in [88500, 92000, 95500] {
        song.position = ms;
        let pixels = render_music(&song, "21:36", Settings::default()).unwrap();
        let mint = pixels
            .chunks_exact(960 * 3)
            .skip(145)
            .take(68)
            .flat_map(|row| row[312 * 3..].chunks_exact(3))
            .filter(|px| px[1] > 180 && px[2] < 150)
            .count();
        assert!(mint > count);
        count = mint;
    }
}
#[test]
#[ignore = "release animation throughput check"]
fn music_frames() {
    let mut page = Page::demo();
    page.cover = vec![120; 460 * 460 * 4].into();
    let mut stream = crate::transport::Stream::default();
    struct Sink;
    impl std::io::Write for Sink {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            Ok(std::hint::black_box(data).len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl crate::transport::Panel for Sink {
        fn present(&mut self, _: [u8; 8]) -> io::Result<()> {
            Ok(())
        }
    }
    let start = std::time::Instant::now();
    let mut renderer = MusicRenderer::default();
    for n in 0..60 {
        page.position = 87000 + n * 50;
        let frame = renderer
            .render(&page, "21:36", Settings::default())
            .unwrap();
        stream.submit(&mut Sink, frame).unwrap();
    }
    eprintln!(
        "Render and packet encoding per frame: {:?}",
        start.elapsed() / 60
    );
}
