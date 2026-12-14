mod legacy;
mod lyrics;
pub use lyrics::Lyrics;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Graphics::Imaging::*,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

struct Apartment;
impl Apartment {
    fn new() -> Option<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok()? }
        Some(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}
enum Request {
    Poll,
    Control(Command),
    Align(String, String, u64),
}
pub fn hit(mut x: i32, mut y: i32, flip: bool) -> Option<Command> {
    if flip {
        x = 959 - x;
        y = 359 - y
    }
    if !(265..345).contains(&y) {
        return None;
    }
    match x {
        30..110 => Some(Command::Previous),
        110..190 => Some(Command::Toggle),
        190..270 => Some(Command::Next),
        _ => None,
    }
}
#[derive(Default, Clone)]
pub struct Page {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position: u64,
    pub duration: u64,
    pub cover: Arc<[u8]>,
    pub lyrics: Arc<Lyrics>,
    pub loading: bool,
    pub estimated: bool,
}
impl Page {
    pub fn lyric_position(&self) -> u64 {
        self.position.saturating_add(50)
    }
    pub fn progress_pixels(&self) -> i32 {
        if self.duration == 0 {
            return 0;
        }
        (464. * (self.position as f64 / self.duration as f64).min(1.)) as i32
    }
    pub(crate) fn same_frame(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.playing == other.playing
            && self.loading == other.loading
            && self.estimated == other.estimated
            && self.duration == other.duration
            && Arc::ptr_eq(&self.cover, &other.cover)
            && Arc::ptr_eq(&self.lyrics, &other.lyrics)
            && self.position / 1000 == other.position / 1000
            && self.progress_pixels() == other.progress_pixels()
            && self.lyrics.motion(self.lyric_position(), self.duration)
                == other.lyrics.motion(other.lyric_position(), other.duration)
    }
    pub fn demo() -> Self {
        Self {
            title: "潮汐来信".into(),
            artist: "林屿".into(),
            playing: true,
            position: 88000,
            duration: 224000,
            lyrics: Arc::new(lyrics::parse(
                "[01:20]你说等潮水退去\n[01:28]就沿着晚霞走回去\n[01:36]把黄昏寄给你",
            )),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Reading {
    rate: Option<f64>,
    title: String,
    artist: String,
    playing: bool,
    position: Option<u64>,
    duration: u64,
    properties: Option<Properties>,
}
fn qq(id: &str) -> bool {
    let id = id
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        id.as_str(),
        "qqmusic.exe" | "qqmusic" | "qq音乐" | "tencent.qqmusic" | "qqmusicexternal.exe"
    ) || id.starts_with("tencentmusic.qqmusic_")
        || id.starts_with("tencent.qqmusic_")
        || id.ends_with("!qqmusic")
}
fn cover(p: &Properties) -> Option<Arc<[u8]>> {
    let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
    if stream.Size().ok()? > 16_000_000 {
        return None;
    }
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;
    if decoder.PixelWidth().ok()? as u64 * decoder.PixelHeight().ok()? as u64 > 32_000_000 {
        return None;
    }
    let t = BitmapTransform::new().ok()?;
    t.SetScaledWidth(460).ok()?;
    t.SetScaledHeight(460).ok()?;
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &t,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .get()
        .ok()?
        .DetachPixelData()
        .ok()?;
    (data.len() == 460 * 460 * 4).then(|| Arc::from(&data[..]))
}
fn smtc(manager: &Manager) -> Option<Session> {
    let sessions = manager.GetSessions().ok()?;
    let mut paused = None;
    for i in 0..sessions.Size().ok()? {
        let Ok(s) = sessions.GetAt(i) else { continue };
        if !s.SourceAppUserModelId().is_ok_and(|id| qq(&id.to_string())) {
            continue;
        }
        match s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()) {
            Ok(Status::Playing) => return Some(s),
            Ok(Status::Paused) => paused = Some(s),
            _ => {}
        }
    }
    paused
}
fn read(s: Session, command: Option<Command>) -> Option<Reading> {
    if let Some(cmd) = command {
        let _ = match cmd {
            Command::Previous => s.TrySkipPreviousAsync(),
            Command::Toggle => s.TryTogglePlayPauseAsync(),
            Command::Next => s.TrySkipNextAsync(),
        }
        .and_then(|v| v.get());
    }
    let info = s.GetPlaybackInfo().ok()?;
    let playing = info.PlaybackStatus().ok()? == Status::Playing;
    let p = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let mut r = Reading {
        title: p.Title().ok()?.to_string(),
        artist: p.Artist().unwrap_or_default().to_string(),
        playing,
        properties: Some(p),
        ..Default::default()
    };
    if let Ok(t) = s.GetTimelineProperties() {
        r.duration = t.EndTime().ok()?.Duration.max(0) as u64 / 10000;
        let pos = t.Position().ok()?.Duration.max(0) as u64 / 10000;
        let last = t.LastUpdatedTime().ok()?.UniversalTime / 10000 - 11644473600000;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis() as i64;
        let rate = info
            .PlaybackRate()
            .and_then(|v| v.Value())
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or(1.);
        r.rate = Some(rate);
        let drift = if playing && (0..86400000).contains(&(now - last)) {
            ((now - last) as f64 * rate) as u64
        } else {
            0
        };
        if r.duration > 0 || pos > 0 {
            r.position = Some(pos.saturating_add(drift))
        }
    }
    Some(r)
}
#[derive(Default)]
struct Player {
    page: Option<Page>,
    last: Option<Instant>,
    paused: Option<Instant>,
    lookup: Lookup,
}
const RETRY_SECS: [u64; 3] = [2, 5, 12];
#[derive(Default)]
struct Lookup {
    duration: u64,
    due: Option<Instant>,
    pending: Option<mpsc::Receiver<lyrics::Outcome>>,
    attempts: usize,
}
impl Lookup {
    fn new(duration: u64, now: Instant) -> Self {
        Self {
            duration,
            due: Some(now + Duration::from_millis(180)),
            ..Default::default()
        }
    }
    fn tick(
        &mut self,
        p: &mut Page,
        duration: u64,
        now: Instant,
        load: impl FnOnce(String, String, u64) -> mpsc::Receiver<lyrics::Outcome>,
    ) {
        if p.title.is_empty() {
            p.loading = false;
            return;
        }
        // Some SMTC players publish the new title before replacing the old timeline.
        // A new receiver isolates late responses from every previous lookup.
        if duration > 0 && (self.duration == 0 || duration.abs_diff(self.duration) > 250) {
            *self = Self::new(duration, now);
            p.lyrics = Arc::default();
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => lyrics::Outcome::Miss,
            };
            self.pending = None;
            match result {
                lyrics::Outcome::Found(l) => p.lyrics = Arc::new(l),
                lyrics::Outcome::Offline => {}
                lyrics::Outcome::Miss => {
                    self.due = RETRY_SECS
                        .get(self.attempts - 1)
                        .map(|delay| now + Duration::from_secs(*delay));
                }
            }
        }
        if p.playing && self.due.is_some_and(|when| now >= when) {
            self.due = None;
            self.attempts += 1;
            self.pending = Some(load(p.title.clone(), p.artist.clone(), self.duration));
        }
        p.loading = self.pending.is_some() || self.due.is_some();
    }
}
impl Player {
    fn update(&mut self, input: Option<Reading>, now: Instant) -> Option<Page> {
        let elapsed = self
            .last
            .replace(now)
            .map_or(0, |v| now.duration_since(v).as_millis() as u64);
        let Some(r) = input else {
            *self = Self::default();
            return None;
        };
        if r.playing {
            self.paused = None
        } else if self.page.is_none()
            || now.duration_since(*self.paused.get_or_insert(now)) >= Duration::from_secs(15)
        {
            if let Some(page) = &mut self.page {
                page.playing = false
            }
            return None;
        }
        let changed = self
            .page
            .as_ref()
            .is_none_or(|p| p.title != r.title || p.artist != r.artist);
        if changed {
            if !r.playing {
                return None;
            }
            self.lookup = Lookup::new(r.duration, now);
            self.page = Some(Page {
                title: r.title,
                artist: r.artist,
                ..Default::default()
            });
        }
        let p = self.page.as_mut()?;
        if p.cover.is_empty()
            && let Some(image) = r.properties.as_ref().and_then(cover)
        {
            p.cover = image
        }
        p.position = r.position.unwrap_or_else(|| {
            p.position
                .saturating_add(if p.playing { elapsed } else { 0 })
        });
        p.playing = r.playing;
        self.lookup.tick(p, r.duration, now, lyrics::load);
        p.duration = if r.duration > 0 {
            r.duration
        } else {
            p.lyrics.duration
        };
        p.estimated = r.position.is_none();
        if p.duration > 0 {
            p.position = p.position.min(p.duration)
        }
        Some(p.clone())
    }
}

// SMTC drift above advances the last reported position to sample time.
// Only advance by the additional monotonic time since that sample here.
struct Sample {
    when: Instant,
    page: Option<Page>,
    player_found: bool,
    rate: f64,
}
impl Sample {
    fn at(&self, now: Instant) -> Option<Page> {
        let age = now.saturating_duration_since(self.when);
        if age > Duration::from_secs(4) {
            return None;
        }
        let mut page = self.page.clone()?;
        if page.playing {
            page.position = page
                .position
                .saturating_add((age.as_secs_f64() * 1000. * self.rate).round() as u64);
            if page.duration > 0 {
                page.position = page.position.min(page.duration)
            }
        }
        Some(page)
    }
}

// One worker owns COM objects. The UI never waits on the media service or HTTP.
pub struct Monitor {
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<Sample>,
    pub page: Option<Page>,
    sample: Option<Sample>,
    requested: Instant,
    pending: bool,
}
impl Default for Monitor {
    fn default() -> Self {
        let (tx, requests) = mpsc::sync_channel(4);
        let (results, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let Some(_apt) = Apartment::new() else { return };
            let mut manager = None;
            let mut player = Player::default();
            while let Ok(request) = requests.recv() {
                let command = match request {
                    Request::Control(cmd) => Some(cmd),
                    Request::Poll => None,
                    Request::Align(title, artist, pos) => {
                        if let Some(page) = &mut player.page
                            && page.estimated
                            && page.title == title
                            && page.artist == artist
                        {
                            page.position = pos;
                            player.last = Some(Instant::now());
                        }
                        None
                    }
                };
                if manager.is_none() {
                    manager = Manager::RequestAsync().and_then(|op| op.get()).ok()
                }
                let input = if let Some(s) = manager.as_ref().and_then(smtc) {
                    read(s, command)
                } else {
                    legacy::read(command)
                };
                let rate = input.as_ref().and_then(|r| r.rate).unwrap_or(1.);
                let player_found = input.is_some();
                let now = Instant::now();
                let page = player.update(input, now);
                if results
                    .send(Sample {
                        when: now,
                        page,
                        player_found,
                        rate,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let _ = tx.try_send(Request::Poll);
        Self {
            tx,
            rx,
            page: None,
            sample: None,
            requested: Instant::now(),
            pending: true,
        }
    }
}
impl Monitor {
    pub fn active(&self) -> bool {
        self.page.is_some() || self.pending
    }
    pub fn poll(&mut self, heartbeat: bool) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(sample) => {
                    self.sample = Some(sample);
                    self.pending = false;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = false;
                    self.sample = None;
                    break;
                }
            }
        }
        self.update(heartbeat, Instant::now())
    }
    fn update(&mut self, heartbeat: bool, now: Instant) -> bool {
        let page = self.sample.as_ref().and_then(|s| s.at(now));
        let changed = match (&self.page, &page) {
            (None, None) => false,
            (Some(prev), Some(next)) => !prev.same_frame(next),
            _ => true,
        };
        self.page = page;
        let elapsed = now.duration_since(self.requested);
        let due = match &self.page {
            Some(p) if !p.estimated => elapsed >= Duration::from_millis(200),
            Some(_) => elapsed >= Duration::from_secs(1),
            // Keep looking for resume every heartbeat if a paused player
            // is present. Enumerating all audio endpoints is costly when idle.
            None => {
                heartbeat
                    && (self.sample.as_ref().is_some_and(|s| s.player_found)
                        || elapsed >= Duration::from_secs(3))
            }
        };
        if !self.pending && due && self.tx.try_send(Request::Poll).is_ok() {
            self.pending = true;
            self.requested = now;
        }
        changed
    }
    pub fn button(&self, x: i32, y: i32, flip: bool) {
        let Some(p) = &self.page else { return };
        if let Some(cmd) = hit(x, y, flip) {
            let _ = self.tx.try_send(Request::Control(cmd));
        } else if p.estimated && p.duration > 0 {
            let (x, y) = if flip { (959 - x, 359 - y) } else { (x, y) };
            if (393..=857).contains(&x) && (283..341).contains(&y) {
                let pos = (p.duration as f64 * (x - 393) as f64 / 464.) as u64;
                let _ = self
                    .tx
                    .try_send(Request::Align(p.title.clone(), p.artist.clone(), pos));
            }
        }
    }
}
#[test]
#[ignore = "requires QQMusic playing on this desktop"]
fn live_music() {
    let _apt = Apartment::new().unwrap();
    let manager = Manager::RequestAsync().and_then(|v| v.get());
    eprintln!("SMTC service: {:?}", manager.as_ref().map(|_| ()));
    let mut player = Player::default();
    for _ in 0..5 {
        let s = manager.as_ref().ok().and_then(smtc);
        eprintln!("QQMusic SMTC: {}", s.is_some());
        let r = if let Some(s) = s {
            read(s, None)
        } else {
            legacy::read(None)
        };
        if let Some(r) = &r {
            eprintln!(
                "{} / {} playing={} pos={:?} total={}",
                r.title, r.artist, r.playing, r.position, r.duration
            );
        }
        if let Some(page) = player.update(r, Instant::now()) {
            eprintln!(
                "cover={} lines={} format={} loading={}",
                page.cover.len(),
                page.lyrics.lines.len(),
                page.lyrics.timing(),
                page.loading
            );
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    assert!(player.page.is_some())
}
#[test]
#[ignore = "requires active QQMusic SMTC session on this desktop"]
fn live_sync() {
    let _apt = Apartment::new().unwrap();
    let manager = Manager::RequestAsync().unwrap().get().unwrap();
    let mut monitor = Monitor::default();
    let mut delta = Vec::new();
    let mut lines = 0;
    for i in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        monitor.poll(i % 20 == 0);
        if let Some(p) = &monitor.page
            && !p.estimated
            && p.playing
        {
            lines = p.lyrics.lines.len();
            if i % 4 == 0
                && let Some(r) = smtc(&manager).and_then(|s| read(s, None))
                && r.title == p.title
                && let Some(pos) = r.position
            {
                delta.push(pos.abs_diff(p.position))
            }
        }
    }
    delta.sort_unstable();
    eprintln!("SMTC comparison (ms): {delta:?}, timed lines: {lines}");
    assert!(delta.len() >= 5);
    assert!(delta[delta.len() / 2] < 150);
}
#[test]
fn retry_schedule_and_stop() {
    let t = Instant::now();
    let mut p = Page::demo();
    let mut state = Lookup::new(42000, t);
    let mut tick = |ms: u64, should_load: bool| {
        let mut requested = false;
        state.tick(&mut p, 42000, t + Duration::from_millis(ms), |_, _, _| {
            requested = true;
            let (tx, rx) = mpsc::channel();
            tx.send(lyrics::Outcome::Miss).unwrap();
            rx
        });
        assert_eq!(requested, should_load);
    };
    tick(0, false);
    tick(200, true);
    for (failure, next) in [(300, 2300), (2400, 7400), (7500, 19500)] {
        tick(failure, false);
        tick(next - 1, false);
        tick(next, true);
    }
    tick(19600, false);
    tick(60000, false);
    assert_eq!(state.attempts, 4);
    assert!(!p.loading);
}
#[test]
fn corrected_metadata_discards_old_result() {
    let t = Instant::now();
    let mut p = Page::demo();
    let mut state = Lookup::new(180000, t);
    let (old, rx) = mpsc::channel();
    state.tick(&mut p, 180000, t + Duration::from_millis(200), |_, _, _| rx);
    state.tick(
        &mut p,
        285234,
        t + Duration::from_millis(400),
        |_, _, _| panic!(),
    );
    assert!(old.send(lyrics::Outcome::Miss).is_err());
    assert!(p.lyrics.lines.is_empty());
    state.tick(
        &mut p,
        285234,
        t + Duration::from_millis(600),
        |_, _, duration| {
            assert_eq!(duration, 285234);
            let (tx, rx) = mpsc::channel();
            tx.send(lyrics::Outcome::Found(lyrics::parse("[00:01]新")))
                .unwrap();
            rx
        },
    );
    for n in [1, 2, 30] {
        state.tick(
            &mut p,
            285234,
            t + Duration::from_secs(n),
            |_, _, _| panic!(),
        );
        assert_eq!(p.lyrics.at(1000)[1], "新");
        assert!(!p.loading)
    }
}
#[test]
fn switching_resets_pending() {
    let t = Instant::now();
    let mut player = Player::default();
    let track = |name: &str| {
        Some(Reading {
            title: name.into(),
            playing: true,
            ..Default::default()
        })
    };
    player.update(track("甲"), t);
    let (old, rx) = mpsc::channel();
    player.lookup.pending = Some(rx);
    let new = player
        .update(track("乙"), t + Duration::from_millis(250))
        .unwrap();
    assert_eq!(new.title, "乙");
    assert!(new.loading);
    assert!(old.send(lyrics::Outcome::Miss).is_err());
    assert_eq!(player.lookup.attempts, 0);
}
#[test]
fn compensation_only_advances_lyrics() {
    let mut page = Page::demo();
    page.position = 95949;
    assert_eq!(page.lyrics.at(page.lyric_position())[1], "就沿着晚霞走回去");
    page.position += 1;
    assert_eq!(page.lyrics.at(page.lyric_position())[1], "把黄昏寄给你");
    assert_eq!(page.position, 95950);
    assert_eq!(page.progress_pixels(), (95950 * 464) / 224000);
}
#[test]
fn idle_backoff_preserves_resume_and_playback_rates() {
    let t = Instant::now();
    for (page, player_found, due_ms) in [
        (None, false, 3000),
        (None, true, 1000),
        (Some(Page::demo()), true, 200),
        (
            Some(Page {
                estimated: true,
                ..Page::demo()
            }),
            true,
            1000,
        ),
    ] {
        let (tx, requests) = mpsc::sync_channel(4);
        let mut monitor = Monitor {
            tx,
            rx: mpsc::channel().1,
            sample: Some(Sample {
                when: t,
                page,
                player_found,
                rate: 1.,
            }),
            page: None,
            requested: t,
            pending: false,
        };
        for ms in (50..due_ms).step_by(50) {
            monitor.update(ms % 1000 == 0, t + Duration::from_millis(ms));
            assert!(requests.try_recv().is_err());
        }
        monitor.update(due_ms % 1000 == 0, t + Duration::from_millis(due_ms));
        assert!(matches!(requests.try_recv(), Ok(Request::Poll)));
        monitor.update(true, t + Duration::from_secs(6));
        assert!(requests.try_recv().is_err());
    }
}
#[test]
fn timeline_at_render() {
    let t = Instant::now();
    let mut s = Sample {
        when: t,
        page: Some(Page::demo()),
        player_found: true,
        rate: 1.0,
    };
    assert_eq!(
        s.at(t + Duration::from_millis(1850)).unwrap().position,
        89850
    );
    assert_eq!(
        s.at(t + Duration::from_millis(1900)).unwrap().position,
        89900
    );
    s.rate = 1.5;
    assert_eq!(
        s.at(t + Duration::from_millis(200)).unwrap().position,
        88300
    );
    let p = s.page.as_mut().unwrap();
    p.position = 95999;
    p.playing = false;
    assert_eq!(s.at(t + Duration::from_secs(2)).unwrap().position, 95999);
    s.page.as_mut().unwrap().playing = true;
    let before = s.at(t).unwrap();
    let after = s.at(t + Duration::from_millis(1)).unwrap();
    assert!(!before.same_frame(&after));
    assert_eq!(after.lyrics.at(after.position)[1], "把黄昏寄给你");
    s.page.as_mut().unwrap().position = 1000;
    assert_eq!(s.at(t).unwrap().position, 1000);
    assert!(s.at(t + Duration::from_secs(5)).is_none());
}
#[test]
fn playback_switch() {
    assert!(
        qq("QQMusic.exe") && qq("Tencent.QQMusic") && !qq("browser.exe") && !qq("NotQQMusic.exe")
    );
    let mut player = Player::default();
    let t = Instant::now();
    let sample = |playing| {
        Some(Reading {
            playing,
            ..Default::default()
        })
    };
    assert!(player.update(sample(false), t).is_none());
    assert!(player.update(sample(true), t).unwrap().playing);
    assert!(
        !player
            .update(sample(false), t + Duration::from_secs(1))
            .unwrap()
            .playing
    );
    assert!(
        player
            .update(sample(false), t + Duration::from_secs(16))
            .is_none()
    );
    assert!(
        player
            .update(sample(true), t + Duration::from_secs(17))
            .is_some()
    );
    assert!(player.update(None, t + Duration::from_secs(18)).is_none());
}
#[test]
fn buttons() {
    for (x, cmd) in [
        (70, Command::Previous),
        (150, Command::Toggle),
        (230, Command::Next),
    ] {
        assert_eq!(hit(x, 305, false), Some(cmd));
        assert_eq!(hit(959 - x, 54, true), Some(cmd));
    }
    assert_eq!(hit(150, 120, false), None);
}
