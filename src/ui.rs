mod sampler;
use crate::{
    shell,
    usb::{self, Event},
};
use pulse_panel::{display, game, metrics::Snapshot, settings::Settings};
use std::{
    borrow::Cow,
    io,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};
const W: i32 = 1040;
const H: i32 = 746;
const INK: u32 = 0xf1f2f4;
const MUTED: u32 = 0xa4acb6;
const GREEN: u32 = 0x64dac9;
const BASE: u32 = 0x101215;
fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
fn info(w: i32, h: i32, bits: u16) -> BITMAPINFO {
    let mut i = BITMAPINFO::default();
    i.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    i.bmiHeader.biWidth = w;
    i.bmiHeader.biHeight = -h;
    i.bmiHeader.biPlanes = 1;
    i.bmiHeader.biBitCount = bits;
    i
}
struct Surface {
    dc: HDC,
    old: HGDIOBJ,
    bmp: HBITMAP,
    bits: *mut u8,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
impl Surface {
    fn new() -> io::Result<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info(W, H, 32), 0, &mut bits, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                return Err(io::Error::last_os_error());
            }
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(Self {
                dc,
                old,
                bmp,
                bits: bits.cast(),
            })
        }
    }
    fn box_at(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        unsafe {
            let brush = CreateSolidBrush(rgb(c));
            let old = SelectObject(self.dc, brush);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            RoundRect(self.dc, x, y, x + w + 1, y + h + 1, r * 2, r * 2);
            SelectObject(self.dc, old);
            SelectObject(self.dc, pen);
            DeleteObject(brush);
        }
    }
    fn label(&self, x: i32, y: i32, size: i32, color: u32, t: &str) {
        unsafe {
            let f = CreateFontW(
                -size,
                0,
                0,
                0,
                if size >= 18 { 600 } else { 400 },
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                if t.is_ascii() {
                    w!("Segoe UI")
                } else {
                    w!("Microsoft YaHei UI")
                },
            );
            let old = SelectObject(self.dc, f);
            SetTextColor(self.dc, rgb(color));
            let buf: Vec<u16> = t.encode_utf16().collect();
            TextOutW(self.dc, x, y, buf.as_ptr(), buf.len() as i32);
            SelectObject(self.dc, old);
            DeleteObject(f);
        }
    }
    fn draw(
        &self,
        pixels: &[u8],
        s: Settings,
        status: &str,
        active: bool,
        saved: bool,
        options: (bool, bool, bool),
    ) {
        let (startup, has_temp, fps) = options;
        self.box_at(0, 0, W, H, 0, BASE);
        self.box_at(28, 21, 32, 32, 8, GREEN);
        for (i, h) in [7, 18, 12].into_iter().enumerate() {
            self.box_at(35 + i as i32 * 7, 46 - h, 4, h, 1, BASE)
        }
        self.label(73, 23, 21, INK, "Pulse Panel");
        self.label(840, 28, 14, MUTED, "VK03     /     960 × 360");
        self.box_at(28, 72, 984, 1, 0, 0x303238);
        self.label(28, 88, 24, INK, "屏幕设置");
        self.label(28, 125, 14, MUTED, "硬件监控");
        self.box_at(230, 94, 170, 37, 8, if fps { 0x19312e } else { 0x252931 });
        self.label(
            250,
            102,
            14,
            GREEN,
            if fps {
                "游戏帧率   ·   已启用"
            } else {
                "启用游戏帧率监控"
            },
        );
        self.box_at(
            418,
            94,
            170,
            37,
            8,
            if has_temp { 0x19312e } else { 0x252931 },
        );
        self.label(
            438,
            102,
            14,
            GREEN,
            if has_temp {
                "CPU 温度   ·   已连接"
            } else {
                "启用 CPU 温度监控"
            },
        );
        self.label(625, 102, 14, INK, "开机启动并连接");
        self.box_at(751, 102, 41, 22, 11, if startup { GREEN } else { 0x414953 });
        self.box_at(
            if startup { 772 } else { 754 },
            105,
            16,
            16,
            8,
            if startup { BASE } else { INK },
        );
        self.box_at(831, 101, 1, 24, 0, 0x35383f);
        self.box_at(877, 108, 8, 8, 4, GREEN);
        self.label(895, 102, 14, INK, "实时数据  ·  1 秒");
        self.box_at(16, 155, 1008, 408, 16, 0x1b1d21);
        for i in 0..67 {
            for j in 0..27 {
                if !(1..66).contains(&i) || !(1..26).contains(&j) {
                    self.box_at(25 + i * 15, 164 + j * 15, 2, 2, 1, 0x44484e)
                }
            }
        }
        self.box_at(31, 170, 978, 378, 12, 0x474c54);
        self.box_at(32, 171, 976, 376, 11, 0x060708);
        assert_eq!(pixels.len(), 960 * 360 * 3);
        unsafe {
            StretchDIBits(
                self.dc,
                40,
                179,
                960,
                360,
                0,
                0,
                960,
                360,
                pixels.as_ptr().cast(),
                &info(960, 360, 24),
                0,
                SRCCOPY,
            );
        }
        self.box_at(16, 580, 1008, 105, 14, 0x1a1d21);
        for x in [408, 713] {
            self.box_at(x, 598, 1, 69, 0, 0x35383f)
        }
        for (x, t) in [(40, "主题配色"), (436, "安装方向"), (741, "画面亮度")] {
            self.label(x, 594, 15, INK, t)
        }
        for (i, &(x, width, t)) in BUTTONS.iter().enumerate() {
            let selected = if i < 3 {
                i == s.theme as usize
            } else {
                i == 3 + usize::from(s.flip)
            };
            let fg = if selected { GREEN } else { 0xd0d4dd };
            if selected {
                self.box_at(x, 625, width, 40, 8, GREEN);
            }
            self.box_at(
                x + 1,
                626,
                width - 2,
                38,
                7,
                if selected { 0x19312e } else { 0x252931 },
            );
            if i < 3 {
                let (a, b) = Settings {
                    theme: i as u8,
                    ..s
                }
                .colors();
                self.box_at(x + 13, 639, 12, 12, 6, a);
                self.box_at(x + 21, 639, 12, 12, 6, b);
            }
            self.label(
                x + if i < 3 {
                    41
                } else if i == 3 {
                    36
                } else {
                    28
                },
                635,
                15,
                fg,
                t,
            );
        }
        self.label(947, 594, 15, GREEN, &format!("{}%", s.brightness));
        self.box_at(749, 642, 235, 5, 2, 0x444b53);
        let n = (s.brightness as i32 - 10) * 235 / 90;
        self.box_at(749, 642, n, 5, 2, GREEN);
        self.box_at(741 + n, 636, 17, 17, 9, GREEN);
        self.label(
            27,
            705,
            14,
            if saved { MUTED } else { 0xff814c },
            if saved {
                status
            } else {
                "无法保存设置，请检查程序目录的写入权限"
            },
        );
        self.label(760, 705, 14, MUTED, "恢复默认");
        self.box_at(866, 695, 145, 40, 8, if active { 0x30353d } else { GREEN });
        self.label(
            897,
            705,
            15,
            if active { INK } else { BASE },
            if active {
                "断开机箱屏"
            } else {
                "连接机箱屏"
            },
        );
    }
}
const BUTTONS: [(i32, i32, &str); 5] = [
    (39, 109, "琥珀青"),
    (156, 100, "蓝紫"),
    (264, 100, "单色"),
    (435, 104, "横向"),
    (547, 135, "横向翻转"),
];
const IDLE: &str = "本地预览   ·   关闭窗口后常驻托盘，右键托盘图标可退出";
pub fn snapshot(p: &[u8], has_temp: bool) -> io::Result<()> {
    let canvas = Surface::new()?;
    canvas.draw(
        p,
        Settings::load(),
        IDLE,
        false,
        true,
        (shell::enabled(), has_temp, false),
    );
    unsafe {
        GdiFlush();
        crate::bitmap(
            "window",
            W,
            H,
            std::slice::from_raw_parts(canvas.bits, (W * H * 4) as usize),
        )
    }
}
enum LinkStatus {
    Idle,
    Checking,
    Initializing,
    Connected,
    Failed(String),
}
impl LinkStatus {
    fn label(&self) -> &str {
        match self {
            Self::Idle => IDLE,
            Self::Checking => "正在检查机箱屏…",
            Self::Initializing => "已核对 MCVKC03，正在初始化…",
            Self::Connected => "已连接 MCVKC03   ·   正在同步画面",
            Self::Failed(message) => message,
        }
    }
}
const READING_TEMP: &str = "正在读取技嘉主板 CPU 传感器…";
const SLEEP: u8 = 1;
const END_SESSION: u8 = 2;
const RETRY_SECONDS: u8 = 30;
const RESUME_DELAY: u8 = 2;
struct App {
    hwnd: usize,
    music: pulse_panel::music::Monitor,
    music_renderer: display::MusicRenderer,
    surface: Surface,
    settings: Settings,
    sampler: sampler::Sampler,
    game: game::Monitor,
    data: Snapshot,
    status: LinkStatus,
    notice: Option<String>,
    saved: bool,
    startup: bool,
    tray: bool,
    taskbar: u32,
    retries: u8,
    paused: u8,
    last_recovery: Option<Instant>,
    worker: Option<usb::Worker>,
    temp_pending: u8,
    dragging: bool,
    link: Option<(SyncSender<Vec<u8>>, Receiver<Event>)>,
}
impl App {
    fn toggle_startup(&mut self) {
        match shell::toggle() {
            Ok(v) => self.startup = v,
            Err(e) => self.notice = Some(format!("启动项设置失败  {e}")),
        }
    }
    fn wants_link(&self) -> bool {
        self.link.is_some() || self.retries > 0
    }
    fn stop_link(&mut self) {
        if let Some(worker) = &self.worker {
            worker.stop();
        }
        self.link = None;
    }
    fn wait_for_release(&mut self, ms: u32) {
        if let Some(worker) = &self.worker {
            if worker.wait(ms) {
                self.worker = None;
            } else {
                usb::log("等待 USB 线程释放超时");
            }
        }
    }
    fn pause(&mut self, reason: u8) {
        if self.paused & reason != 0 {
            return;
        }
        self.paused |= reason;
        if self.wants_link() {
            self.stop_link();
            usb::log(if reason == SLEEP {
                "即将休眠，停止送帧"
            } else {
                "会话即将结束，停止送帧"
            });
            // The first new attempt is two timer ticks after resume.
            self.retries = RETRY_SECONDS + RESUME_DELAY;
            self.status = LinkStatus::Checking;
        }
    }
    fn resume(&mut self, reason: u8) {
        if self.paused & reason == 0 {
            return;
        }
        self.paused &= !reason;
        if self.paused == 0 && self.wants_link() {
            self.last_recovery = None;
            usb::log("会话恢复，等待 USB 设备就绪");
        }
    }
    fn start_link(&mut self) {
        if self.paused != 0 || self.link.is_some() {
            return;
        }
        self.notice = None;
        if self.worker.as_ref().is_some_and(|w| !w.wait(0)) {
            self.status = LinkStatus::Failed("正在等待上次 USB 连接释放，请稍后重试".into());
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (st, sr) = mpsc::channel();
        self.worker = Some(usb::Worker::spawn(rx, st, self.hwnd));
        self.link = Some((tx, sr));
        self.status = LinkStatus::Checking;
    }
    fn switch_link(&mut self) {
        self.notice = None;
        self.last_recovery = None;
        if self.wants_link() {
            self.retries = 0;
            self.stop_link();
            self.wait_for_release(400);
            self.status = LinkStatus::Idle;
        } else {
            self.start_link();
        }
    }

    fn poll_link(&mut self) {
        while let Some((_, rx)) = &self.link {
            match rx.try_recv() {
                Ok(Event::Initializing) => self.status = LinkStatus::Initializing,
                Ok(Event::Connected) => {
                    self.retries = 0;
                    self.status = LinkStatus::Connected;
                }
                Ok(Event::Failed(e)) => {
                    if e.kind() == io::ErrorKind::ConnectionAborted
                        && matches!(self.status, LinkStatus::Connected)
                        && self
                            .last_recovery
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
                    {
                        // A second drop within a minute must not spin through
                        // hardware initialization indefinitely.
                        self.last_recovery = Some(Instant::now());
                        self.retries = RETRY_SECONDS + RESUME_DELAY;
                        usb::log("传输中断，准备重新检查设备");
                    } else if e.kind() != io::ErrorKind::NotFound {
                        self.retries = 0;
                    }
                    let mode = if self.retries > 0 {
                        "等待重连"
                    } else {
                        "本地预览"
                    };
                    self.status = LinkStatus::Failed(format!("{mode}   ·   {e}"));
                    self.link = None;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.retries = 0;
                    self.status = LinkStatus::Failed("本地预览   ·   机箱屏连接线程已退出".into());
                    self.link = None;
                }
            }
            self.notice = None;
        }
    }
    fn retry_due(&mut self) -> bool {
        if self.retries == 0 || self.paused != 0 {
            return false;
        }
        self.retries -= 1;
        self.link.is_none() && self.retries.is_multiple_of(5)
    }
    fn accept_sample(&mut self, mut snapshot: Snapshot) {
        // FPS is maintained by the UI and can change while the worker runs.
        snapshot.fps = self.data.fps;
        self.data = snapshot;
        if self.data.cpu.temp.is_some() {
            self.temp_pending = 0;
            if self.notice.as_deref() == Some(READING_TEMP) {
                self.notice = None;
            }
        } else if self.temp_pending > 0 {
            self.temp_pending -= 1;
            if self.temp_pending == 0
                && (self.notice.as_deref() == Some(READING_TEMP)
                    || !matches!(self.status, LinkStatus::Failed(_)))
            {
                self.notice =
                    Some("未读取到 CPU 温度，请确认技嘉 EasyTune 服务正常运行后重试".into());
            }
        }
    }
    fn redraw(&mut self, h: HWND) {
        self.poll_link();
        let wants_link = self.wants_link();
        let frame = match &self.music.page {
            Some(page) => self
                .music_renderer
                .render(page, &self.data.clock, self.settings)
                .map(Cow::Borrowed),
            None => {
                self.music_renderer = Default::default();
                display::render(&self.data, self.settings).map(Cow::Owned)
            }
        };
        if let Ok(p) = frame {
            if unsafe { IsWindowVisible(h) } != 0 || !self.tray {
                self.surface.draw(
                    &p,
                    self.settings,
                    self.notice
                        .as_deref()
                        .unwrap_or_else(|| self.status.label()),
                    wants_link,
                    self.saved,
                    (
                        self.startup,
                        self.data.cpu.temp.is_some(),
                        self.game.active(),
                    ),
                );
                unsafe {
                    InvalidateRect(h, null(), 0);
                }
            }
            if !self.dragging
                && let Some((tx, _)) = &self.link
            {
                let _ = tx.try_send(p.into_owned());
            }
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        if (40..1000).contains(&x) && (179..539).contains(&y) {
            self.music.button(x - 40, y - 179, self.settings.flip);
            return;
        }
        if (90..135).contains(&y) && (615..803).contains(&x) {
            self.toggle_startup()
        } else if (625..665).contains(&y) {
            for (i, &(l, w, _)) in BUTTONS.iter().enumerate() {
                if (l..l + w).contains(&x) {
                    if i < 3 {
                        self.settings.theme = i as u8
                    } else {
                        self.settings.flip = i == 4
                    }
                }
            }
            if (738..999).contains(&x) {
                self.dragging = true;
                self.slide(x)
            }
        } else if (695..736).contains(&y) {
            if (750..850).contains(&x) {
                self.settings = Settings::default()
            }
            if (866..1012).contains(&x) {
                self.switch_link();
            }
        }
    }
    fn slide(&mut self, x: i32) {
        self.settings.brightness = (10 + ((x - 749) * 90 + 117) / 235).clamp(10, 100) as u8;
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if msg == WM_NCCREATE {
            SetWindowLongPtrW(
                h,
                GWLP_USERDATA,
                (*(l as *const CREATESTRUCTW)).lpCreateParams as isize,
            );
        }
        let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut App;
        if ptr.is_null() {
            return DefWindowProcW(h, msg, w, l);
        }
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let x = (l as i16 as i32) * W / r.right.max(1);
        let y = (l >> 16) as i16 as i32 * H / r.bottom.max(1);
        match msg {
            shell::RESTORE => {
                ShowWindow(h, SW_RESTORE);
                SetForegroundWindow(h);
                (*ptr).startup = shell::enabled();
                (*ptr).redraw(h);
            }
            WM_CLOSE if (*ptr).tray => {
                ShowWindow(h, SW_HIDE);
            }
            WM_SYSCOMMAND if (w as u32 & 0xfff0) == SC_MINIMIZE && (*ptr).tray => {
                ShowWindow(h, SW_HIDE);
            }
            shell::TRAY => {
                let choice = match l as u32 {
                    WM_LBUTTONUP => 1,
                    WM_RBUTTONUP => shell::menu(h, (*ptr).wants_link(), (*ptr).startup),
                    _ => 0,
                };
                match choice {
                    1 => {
                        PostMessageW(h, shell::RESTORE, 0, 0);
                    }
                    2 => {
                        (*ptr).switch_link();
                        (*ptr).redraw(h);
                    }
                    3 => {
                        (*ptr).toggle_startup();
                        (*ptr).redraw(h);
                    }
                    4 => {
                        DestroyWindow(h);
                    }
                    _ => {}
                }
            }
            m if m != 0 && m == (*ptr).taskbar => {
                (*ptr).tray = shell::notify(h, true);
                if !(*ptr).tray {
                    ShowWindow(h, SW_SHOW);
                }
            }

            WM_CREATE => {
                (*ptr).hwnd = h as usize;
                let a = &mut *ptr;
                a.redraw(h);
                SetTimer(h, 1, 1000, None);
                SetTimer(h, 2, 50, None);
            }
            crate::touch::PRESS => {
                let a = &mut *ptr;
                if a.link.is_some() && w < 960 && (0..360).contains(&l) {
                    a.music.button(w as i32, l as i32, a.settings.flip);
                }
            }
            WM_QUERYENDSESSION => {
                (*ptr).pause(END_SESSION);
                return 1;
            }
            WM_ENDSESSION => {
                if w != 0 {
                    (*ptr).pause(END_SESSION);
                    (*ptr).wait_for_release(1500);
                } else {
                    (*ptr).resume(END_SESSION);
                }
            }
            WM_POWERBROADCAST => {
                match w as u32 {
                    PBT_APMSUSPEND => {
                        (*ptr).pause(SLEEP);
                        (*ptr).wait_for_release(1200);
                    }
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => {
                        (*ptr).resume(SLEEP)
                    }
                    _ => return DefWindowProcW(h, msg, w, l),
                }
                return 1;
            }
            WM_TIMER if (*ptr).paused != 0 => return 0,
            WM_TIMER if w == 2 => {
                let a = &mut *ptr;
                if (IsWindowVisible(h) == 0 || IsIconic(h) != 0) && a.link.is_none() {
                    KillTimer(h, 2);
                    return 0;
                }
                if a.music.poll(false) {
                    a.redraw(h)
                }
                if !a.music.active() {
                    KillTimer(h, 2);
                }
            }
            WM_TIMER if w == 1 => {
                let a = &mut *ptr;
                a.poll_link();
                if a.retry_due() {
                    a.start_link();
                }
                if (IsWindowVisible(h) == 0 || IsIconic(h) != 0) && a.link.is_none() {
                    a.game.pause();
                    a.music_renderer = Default::default();
                    return 0;
                }
                let was_enabled = a.game.active();
                a.data.fps = a.game.sample();
                let changed = a.music.poll(true);
                if a.music.active() {
                    SetTimer(h, 2, 50, None);
                }
                if was_enabled && !a.game.active() && !matches!(a.status, LinkStatus::Failed(_)) {
                    a.notice = Some("游戏帧率采集已停止，请重新启用并允许管理员授权".into());
                }
                // A full message queue may have dropped the READY notification.
                // Pick up that result here. Keep FPS responsive if a driver stalls.
                let missed = a.sampler.take();
                let requested = a.sampler.request(a.hwnd);
                if let Some(snapshot) = missed {
                    a.accept_sample(snapshot);
                    a.redraw(h);
                } else if changed || !requested {
                    a.redraw(h);
                }
            }
            sampler::READY => {
                let a = &mut *ptr;
                let Some(snapshot) = a.sampler.take() else {
                    return 0;
                };
                if a.paused != 0
                    || ((IsWindowVisible(h) == 0 || IsIconic(h) != 0) && a.link.is_none())
                {
                    return 0;
                }
                a.accept_sample(snapshot);
                a.redraw(h);
            }
            WM_LBUTTONDOWN if (230..400).contains(&x) && (94..131).contains(&y) => {
                let a = &mut *ptr;
                if a.game.active() {
                    a.game.stop();
                    a.data.fps = None;
                    a.notice = Some("已关闭游戏帧率监控".into());
                } else if let Err(e) = a.game.start(|| shell::start_fps(h, false)) {
                    a.game.stop();
                    a.notice = Some(format!("帧率监控未启动  {e}"));
                } else {
                    a.notice = Some("正在检测前台游戏   ·   再次点击可关闭帧率监控".into());
                }
                a.redraw(h);
            }
            WM_LBUTTONDOWN
                if (418..588).contains(&x)
                    && (94..131).contains(&y)
                    && (*ptr).data.cpu.temp.is_none() =>
            {
                if let Err(e) = shell::start_sensor(h) {
                    (*ptr).notice = Some(format!("温度读取未启动  {e}"));
                } else {
                    (*ptr).temp_pending = 15;
                    (*ptr).notice = Some(READING_TEMP.into());
                }
                (*ptr).redraw(h);
            }
            WM_LBUTTONDOWN => {
                let a = &mut *ptr;
                let old = a.settings;
                a.click(x, y);
                if old != a.settings && !a.dragging {
                    a.saved = a.settings.save().is_ok()
                }
                a.redraw(h);
                if a.dragging {
                    SetCapture(h);
                }
            }
            WM_MOUSEMOVE if (*ptr).dragging => {
                let a = &mut *ptr;
                a.slide(x);
                a.redraw(h);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED if (*ptr).dragging => {
                let a = &mut *ptr;
                a.dragging = false;
                a.saved = a.settings.save().is_ok();
                a.redraw(h);
                ReleaseCapture();
            }
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, null_mut());
                StretchBlt(
                    dc,
                    0,
                    0,
                    r.right,
                    r.bottom,
                    (*ptr).surface.dc,
                    0,
                    0,
                    W,
                    H,
                    SRCCOPY,
                );
                EndPaint(h, &ps);
            }
            WM_DESTROY => {
                (*ptr).stop_link();
                (*ptr).wait_for_release(1500);
                shell::notify(h, false);
                KillTimer(h, 1);
                KillTimer(h, 2);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(h, msg, w, l),
        }
        0
    }
}
pub fn run() -> io::Result<()> {
    unsafe {
        SetProcessDPIAware();
        let tray_start = std::env::args().nth(1).as_deref() == Some("--tray");
        let name = w!("PulsePanel.VK03.v2");
        let existing = FindWindowW(name, null());
        if !existing.is_null() {
            if std::env::args().nth(1).as_deref() == Some("--check-tray") {
                return Err(io::Error::other("existing instance"));
            }
            if !tray_start {
                PostMessageW(existing, shell::RESTORE, 0, 0);
            }
            return Ok(());
        }
        let (sampler, data) = sampler::Sampler::start()?;
        let mut app = Box::new(App {
            hwnd: 0,
            music: Default::default(),
            music_renderer: Default::default(),
            surface: Surface::new()?,
            settings: Settings::load(),
            data,
            sampler,
            game: Default::default(),
            status: LinkStatus::Idle,
            notice: None,
            saved: true,
            startup: shell::enabled(),
            tray: false,
            taskbar: 0,
            retries: 0,
            paused: 0,
            last_recovery: None,
            worker: None,
            temp_pending: 0,
            dragging: false,
            link: None,
        });
        let instance = GetModuleHandleW(null());

        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            lpszClassName: name,
            hInstance: instance,
            hIcon: shell::icon(GetSystemMetrics(SM_CXICON)),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(io::Error::last_os_error());
        }
        let scale = ((GetSystemMetrics(SM_CYSCREEN) - 110) as f32 / H as f32)
            .min((GetSystemMetrics(SM_CXSCREEN) - 60) as f32 / W as f32)
            .min(1.);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut r = RECT {
            right: (W as f32 * scale) as i32,
            bottom: (H as f32 * scale) as i32,
            ..Default::default()
        };
        AdjustWindowRect(&mut r, style, 0);
        let h = CreateWindowExW(
            0,
            name,
            w!("Pulse Panel"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            r.right - r.left,
            r.bottom - r.top,
            null_mut(),
            null_mut(),
            instance,
            (&mut *app as *mut App).cast(),
        );
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&1i32 as *const i32).cast(),
            4,
        );
        SendMessageW(
            h,
            WM_SETICON,
            ICON_SMALL as usize,
            shell::icon(GetSystemMetrics(SM_CXSMICON)) as isize,
        );
        app.taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        app.tray = shell::notify(h, true);
        if tray_start {
            app.retries = RETRY_SECONDS;
        }
        if tray_start || std::env::args().nth(1).as_deref() == Some("--connect") {
            app.start_link();
            app.redraw(h);
        }
        if !tray_start || !app.tray {
            ShowWindow(h, SW_SHOW);
        }
        if std::env::args().nth(1).as_deref() == Some("--check-tray") {
            let added = app.tray && !shell::icon(16).is_null() && !shell::icon(32).is_null();
            if added {
                SendMessageW(h, WM_CLOSE, 0, 0);
            }
            let hidden = IsWindowVisible(h) == 0;
            if added {
                SendMessageW(h, shell::RESTORE, 0, 0);
            }
            let visible = IsWindowVisible(h) != 0;
            DestroyWindow(h);
            if !added || !hidden || !visible {
                return Err(io::Error::other("tray self-check failed"));
            }
            return Ok(());
        }
        let need_temperature = app.data.cpu.temp.is_none();
        match app.game.start(|| shell::start_fps(h, need_temperature)) {
            Ok(()) if need_temperature => app.temp_pending = 15,
            Ok(()) => {}
            Err(e) if !matches!(app.status, LinkStatus::Failed(_)) => {
                app.notice = Some(format!("监控未启动，可点击上方按钮重试  {e}"))
            }
            Err(_) => {}
        }
        app.redraw(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulse_panel::metrics::Metrics;
    fn test_app() -> App {
        App {
            surface: Surface::new().unwrap(),
            hwnd: 0,
            music: Default::default(),
            music_renderer: Default::default(),
            settings: Settings::default(),
            data: pulse_panel::metrics::Demo.sample(),
            sampler: sampler::Sampler::start().unwrap().0,
            game: Default::default(),
            status: LinkStatus::Idle,
            notice: None,
            saved: true,
            startup: shell::enabled(),
            tray: false,
            taskbar: 0,
            retries: 0,
            paused: 0,
            last_recovery: None,
            worker: None,
            temp_pending: 0,
            dragging: false,
            link: None,
        }
    }
    #[test]
    fn background_reading_preserves_current_fps_and_temperature_status() {
        use pulse_panel::metrics::{Demo, Fps};
        let mut a = test_app();
        let fps = Some(Fps {
            current: 120,
            average: 115,
            low: Some(87),
        });
        a.data.fps = fps;
        a.temp_pending = 15;
        a.notice = Some(READING_TEMP.into());
        a.accept_sample(Demo.sample());
        assert_eq!(a.data.fps, fps);
        assert!(a.notice.is_none());
        assert_eq!(a.temp_pending, 0);
        a.data.fps = None;
        let mut stale = Demo.sample();
        stale.fps = fps;
        a.accept_sample(stale);
        assert!(a.data.fps.is_none());
    }
    #[test]
    fn suspend_and_cancelled_shutdown_restore_only_requested_links() {
        let mut a = test_app();
        a.pause(SLEEP);
        a.resume(SLEEP);
        assert!(!a.wants_link());
        let (frames, rx) = mpsc::sync_channel(1);
        a.link = Some((frames, mpsc::channel().1));
        a.pause(END_SESSION);
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        a.pause(SLEEP);
        a.resume(END_SESSION);
        assert!(!(0..40).any(|_| a.retry_due()));
        a.resume(SLEEP);
        assert!(!a.retry_due());
        a.resume(SLEEP);
        assert!(a.retry_due());
        a.switch_link();
        assert!(!a.wants_link());
        assert!(!(0..40).any(|_| a.retry_due()));
    }

    #[test]
    fn recover_a_transient_loss_but_stop_a_reconnect_loop() {
        let mut a = test_app();
        for first in [true, false] {
            let (tx, rx) = mpsc::channel();
            a.link = Some((mpsc::sync_channel(1).0, rx));
            tx.send(Event::Connected).unwrap();
            tx.send(Event::Failed(io::ErrorKind::ConnectionAborted.into()))
                .unwrap();
            a.poll_link();
            assert!(a.link.is_none());
            assert_eq!(a.wants_link(), first);
            assert!(!a.retry_due());
            assert_eq!(a.retry_due(), first);
        }
    }

    #[test]
    fn retry_uses_usb_result_even_when_notice_changes() {
        let mut a = test_app();
        a.retries = 30;
        let (tx, rx) = mpsc::channel();
        a.link = Some((mpsc::sync_channel(1).0, rx));
        tx.send(Event::Failed(io::Error::new(
            io::ErrorKind::NotFound,
            "USB 代码 43",
        )))
        .unwrap();
        a.poll_link();
        assert!(a.link.is_none());
        a.notice = Some(READING_TEMP.into());
        let due: Vec<_> = (1..=35).filter(|_| a.retry_due()).collect();
        assert_eq!(due, [5, 10, 15, 20, 25, 30]);
        assert!(a.status.label().contains("代码 43"));
    }

    #[test]
    fn stop_retries_on_success_permanent_error_or_manual_disconnect() {
        let mut a = test_app();
        for result in [
            Some(Event::Connected),
            Some(Event::Failed(io::Error::other("型号不匹配"))),
            None,
        ] {
            a.retries = 26;
            let (tx, rx) = mpsc::channel();
            a.link = Some((mpsc::sync_channel(1).0, rx));
            if let Some(event) = result {
                tx.send(event).unwrap();
                a.poll_link();
            } else {
                a.switch_link();
            }
            assert_eq!(a.retries, 0);
            assert!(!a.retry_due());
        }
    }
    #[test]
    fn controls() {
        let mut a = test_app();
        a.click(192, 640);
        a.click(601, 635);
        a.click(749, 638);
        assert_eq!(
            a.settings,
            Settings {
                theme: 1,
                flip: true,
                brightness: 10
            }
        );
        a.slide(1008);
        assert_eq!(a.settings.brightness, 100);
        a.click(775, 705);
        assert_eq!(a.settings, Settings::default());
    }
}
