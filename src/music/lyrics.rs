mod cache;
mod qrc;
use serde_json::Value;
use std::{fs, path::Path, sync::mpsc, thread, time::Duration};
use windows::{
    Foundation::Uri,
    Security::Cryptography::{BinaryStringEncoding, CryptographicBuffer},
    Web::Http::{
        Filters::{HttpBaseProtocolFilter, HttpCookieUsageBehavior},
        HttpClient,
    },
    core::HSTRING,
};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Lyrics {
    pub lines: Vec<(u64, String)>,
    pub duration: u64,
    words: std::collections::BTreeMap<u64, Vec<Word>>,
    qrc: bool,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Word {
    start: u64,
    end: u64,
    // UTF-16 ranges map directly to GDI font metrics.
    from: usize,
    to: usize,
}
#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) struct Motion {
    pub index: usize,
    pub shift: f32,
    pub from: usize,
    pub to: usize,
    pub fill: f32,
}
fn fraction(ms: u64, start: u64, end: u64) -> f32 {
    (ms.saturating_sub(start) as f32 / end.saturating_sub(start).max(1) as f32).min(1.)
}
impl Lyrics {
    pub fn timing(&self) -> &'static str {
        if self.lines.is_empty() {
            ""
        } else if self.qrc {
            "QRC"
        } else if !self.words.is_empty() {
            "YRC"
        } else {
            "逐行"
        }
    }
    pub(crate) fn motion(&self, ms: u64, total: u64) -> Motion {
        // index counts started lines. Center the scroll around each onset.
        let index = self.lines.partition_point(|(t, _)| *t <= ms);
        let mut m = Motion {
            index,
            ..Default::default()
        };
        for n in [index.wrapping_sub(1), index] {
            let Some(&(t, _)) = self.lines.get(n) else {
                continue;
            };
            let left = self.lines.get(n.wrapping_sub(1)).map_or(0, |v| v.0);
            let right = self.lines.get(n + 1).map_or(u64::MAX, |v| v.0);
            let half = 200.min((t - left) / 2).min((right - t) / 2);
            if half > 0 && ms.abs_diff(t) < half {
                let u = fraction(ms, t - half, t.saturating_add(half));
                let ease = u * u * (3. - 2. * u);
                m.shift = if n == index { -ease } else { 1. - ease };
                break;
            }
        }
        let Some((start, text)) = self.lines.get(index.wrapping_sub(1)) else {
            return m;
        };
        if let Some(words) = self.words.get(start) {
            let i = words.partition_point(|w| w.start <= ms).saturating_sub(1);
            let w = &words[i];
            m.from = w.from;
            m.to = w.to;
            m.fill = fraction(ms, w.start, w.end);
        } else {
            let end = self.lines.get(index).map_or(total, |v| v.0);
            let span = if end > *start {
                (end - start).min(12000)
            } else {
                5000
            };
            m.to = text.encode_utf16().count();
            m.fill = fraction(ms, *start, start.saturating_add(span));
        }
        m
    }
    pub fn at(&self, ms: u64) -> [&str; 3] {
        let i = self.lines.partition_point(|(t, _)| *t <= ms);
        [i.wrapping_sub(2), i.wrapping_sub(1), i]
            .map(|n| self.lines.get(n).map_or("", |v| v.1.as_str()))
    }
}
fn timestamp(s: &str) -> Option<u64> {
    let (m, sec) = s.split_once(':')?;
    let (sec, f) = sec.split_once('.').unwrap_or((sec, ""));
    if !f.bytes().all(|v| v.is_ascii_digit()) {
        return None;
    }
    let sec = sec.parse::<u64>().ok()?;
    let m = m.parse::<u64>().ok()?;
    if sec >= 60 || m > 1440 {
        return None;
    }
    Some((60 * m + sec) * 1000 + format!("{f}000")[..3].parse::<u64>().ok()?)
}
pub fn parse(s: &str) -> Lyrics {
    let mut lines = vec![];
    let mut offset = 0i64;
    for row in s.trim_start_matches('\u{feff}').lines() {
        let mut rest = row.trim();
        let mut stamps = vec![];
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|v| v.split_once(']')) {
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse().unwrap_or(0)
            }
            if let Some(t) = timestamp(tag) {
                stamps.push(t)
            }
            rest = tail;
        }
        let text = rest.trim();
        if !text.is_empty() {
            for t in stamps {
                lines.push((t, text.chars().take(256).collect::<String>()))
            }
        }
    }
    lines.sort_by_key(|v| v.0);
    lines.dedup_by_key(|v| v.0);
    for (t, _) in &mut lines {
        *t = t.saturating_add_signed(offset.saturating_neg())
    }
    Lyrics {
        lines,
        ..Default::default()
    }
}
// YRC uses absolute millisecond starts: [start,length](start,length,flags)text...
fn timed(s: &str) -> Lyrics {
    let mut result = Lyrics::default();
    for row in s.lines() {
        let Some((header, mut rest)) = row.trim().strip_prefix('[').and_then(|v| v.split_once(']'))
        else {
            continue;
        };
        let Some(start) = header
            .split_once(',')
            .and_then(|(t, _)| t.parse::<u64>().ok())
        else {
            continue;
        };
        let mut words = Vec::new();
        let mut text = String::new();
        let mut from = 0;
        while let Some((tag, tail)) = rest.strip_prefix('(').and_then(|v| v.split_once(')')) {
            let mut fields = tag.split(',');
            let (Some(t), Some(len)) = (
                fields.next().and_then(|v| v.parse::<u64>().ok()),
                fields.next().and_then(|v| v.parse::<u64>().ok()),
            ) else {
                break;
            };
            let boundary = tail
                .match_indices('(')
                .find(|(i, _)| tail[*i + 1..].starts_with(|c: char| c.is_ascii_digit()))
                .map_or(tail.len(), |v| v.0);
            let (token, next) = tail.split_at(boundary);
            rest = next;
            let to = from + token.encode_utf16().count();
            if to > 512 || words.last().is_some_and(|w: &Word| w.start > t) {
                break;
            }
            if from == to {
                continue;
            }
            text.push_str(token);
            words.push(Word {
                start: t,
                end: t.saturating_add(len.max(1)),
                from,
                to,
            });
            from = to;
        }
        if !words.is_empty() && rest.is_empty() && !text.trim().is_empty() {
            result.lines.push((start, text));
            result.words.insert(start, words);
        }
    }
    result.lines.sort_by_key(|v| v.0);
    result.lines.dedup_by_key(|v| v.0);
    result
}
fn local(dir: &Path, title: &str, artist: &str) -> Option<Lyrics> {
    for name in [
        format!("{artist} - {title}"),
        format!("{title} - {artist}"),
        title.into(),
    ] {
        if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            continue;
        }
        for ext in ["qrc", "yrc", "lrc"] {
            let p = dir.join(format!("{name}.{ext}"));
            if fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() < 512000)
                && let Ok(s) = fs::read_to_string(p)
            {
                let lyrics = match ext {
                    "qrc" => qrc::parse(&s),
                    "yrc" => timed(&s),
                    _ => parse(&s),
                };
                if !lyrics.lines.is_empty() {
                    return Some(lyrics);
                }
            }
        }
    }
    None
}
fn base(s: &str) -> &str {
    let s = s.trim();
    if let Some((name, extra)) = s
        .strip_suffix([')', '）'])
        .and_then(|s| s.rsplit_once(['(', '（']))
    {
        let suffix = extra.to_lowercase();
        let version = [
            "live",
            "cover",
            "version",
            "remix",
            "mix",
            "demo",
            "remaster",
            "instrumental",
            "伴奏",
            "翻唱",
            "现场",
            "纯音乐",
            "加速",
            "降调",
            "版",
            "合唱",
            "原唱",
            "翻自",
        ]
        .iter()
        .any(|v| suffix.contains(v));
        if !version && !name.trim().is_empty() && (!extra.is_ascii() || !name.is_ascii()) {
            return name.trim();
        }
    }
    s
}
fn norm(s: &str) -> String {
    base(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn artists_match(source: &str, expected: &str) -> bool {
    let names = |s: &str| {
        s.split(['/', ',', '&', '、', '，', ';'])
            .map(norm)
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
    };
    let a = names(source);
    let b = names(expected);
    !a.is_empty() && !b.is_empty() && (a == b || (a[0] == b[0] && (a.len() == 1 || b.len() == 1)))
}
fn select(json: &str, title: &str, artist: &str, duration: u64) -> Option<Lyrics> {
    let data: Value = serde_json::from_str(json).ok()?;
    let row = data
        .as_array()?
        .iter()
        .filter(|v| {
            let ms = (v["duration"].as_f64().unwrap_or_default() * 1000.) as u64;
            v["trackName"]
                .as_str()
                .is_some_and(|s| norm(s) == norm(title))
                && v["artistName"]
                    .as_str()
                    .is_some_and(|s| artists_match(s, artist))
                && v["syncedLyrics"].as_str().is_some_and(|s| !s.is_empty())
                && (duration == 0 || ms.abs_diff(duration) <= 3000)
        })
        .min_by_key(|v| {
            if duration == 0 {
                0
            } else {
                ((v["duration"].as_f64().unwrap_or_default() * 1000.) as u64).abs_diff(duration)
            }
        })?;
    let mut result = parse(row["syncedLyrics"].as_str()?);
    result.duration = (row["duration"].as_f64()? * 1000.) as u64;
    Some(result)
}

fn client() -> Option<HttpClient> {
    let filter = HttpBaseProtocolFilter::new().ok()?;
    filter
        .SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies)
        .ok()?;
    filter.SetAllowAutoRedirect(false).ok()?;
    let client = HttpClient::Create(&filter).ok()?;
    client
        .DefaultRequestHeaders()
        .ok()?
        .TryAppendWithoutValidation(
            &"User-Agent".into(),
            &concat!("PulsePanel/", env!("CARGO_PKG_VERSION"), " (Windows)").into(),
        )
        .ok()?;
    Some(client)
}
fn escape(s: &str) -> Option<HSTRING> {
    Uri::EscapeComponent(&HSTRING::from(s)).ok()
}
fn get(client: &HttpClient, url: String) -> Option<String> {
    let op = client
        .GetStringAsync(&Uri::CreateUri(&url.into()).ok()?)
        .ok()?;
    for _ in 0..60 {
        if op.Status().ok()?.0 != 0 {
            let body = op.get().ok()?;
            return (body.len() <= 2_000_000).then(|| body.to_string());
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = op.Cancel();
    None
}
#[derive(Clone, Copy)]
enum Source {
    Qq,
    NetEase,
}
fn search_result<'a>(
    source: Source,
    json: &'a Value,
    title: &str,
    artist: &str,
    duration: u64,
) -> Option<(&'a Value, u64)> {
    let (rows, name, artists, ms, scale) = match source {
        Source::Qq => (
            &json["data"]["song"]["list"],
            "songname",
            "singer",
            "interval",
            1000u64,
        ),
        Source::NetEase => (
            &json["result"]["songs"],
            "name",
            "artists",
            "duration",
            1u64,
        ),
    };
    let expected = norm(title);
    if expected.is_empty() {
        return None;
    }
    rows.as_array()?
        .iter()
        .filter_map(|v| {
            let length = v[ms].as_u64()?.checked_mul(scale)?;
            if duration != 0 && length.abs_diff(duration) > 3000 {
                return None;
            }
            if norm(v[name].as_str()?) != expected {
                return None;
            }
            let singers = v[artists]
                .as_array()?
                .iter()
                .filter_map(|s| s["name"].as_str())
                .collect::<Vec<_>>()
                .join("/");
            artists_match(&singers, artist).then_some((v, length))
        })
        .min_by_key(|(_, len)| {
            if duration > 0 {
                len.abs_diff(duration)
            } else {
                0
            }
        })
}
fn provider(
    client: &HttpClient,
    source: Source,
    title: &str,
    artist: &str,
    duration: u64,
) -> Option<Lyrics> {
    let q = escape(&format!("{} {}", base(title), base(artist)))?;
    let url = match source {
        Source::Qq => {
            format!("https://c.y.qq.com/soso/fcgi-bin/client_search_cp?w={q}&format=json&p=1&n=12")
        }
        Source::NetEase => {
            format!("https://music.163.com/api/search/get/web?s={q}&type=1&offset=0&limit=12")
        }
    };
    let search: Value = serde_json::from_str(&get(client, url)?).ok()?;
    let (row, ms) = search_result(source, &search, title, artist, duration)?;
    let lrc = match source {
        Source::Qq => {
            let id = row["songid"].as_u64()?;
            let mid = row["songmid"].as_str()?;
            if let Some(lyrics) = qrc::fetch(client, id, mid, ms) {
                return Some(lyrics);
            }
            let data = serde_json::json!({"comm":{"ct":24,"cv":0},"req":{"module":"music.musichallSong.PlayLyricInfo","method":"GetPlayLyricInfo","param":{"songID":id,"songMID":mid,"qrc":0,"trans":0,"roma":0,"crypt":0,"lrc_t":0}}});
            let data = escape(&data.to_string())?;
            let raw: Value = serde_json::from_str(&get(
                client,
                format!("https://u.y.qq.com/cgi-bin/musicu.fcg?data={data}"),
            )?)
            .ok()?;
            let encoded = raw["req"]["data"]["lyric"].as_str()?;
            let bytes = CryptographicBuffer::DecodeFromBase64String(&encoded.into()).ok()?;
            CryptographicBuffer::ConvertBinaryToString(BinaryStringEncoding::Utf8, &bytes)
                .ok()?
                .to_string()
        }
        Source::NetEase => {
            let id = row["id"].as_u64()?;
            let url = format!(
                "https://music.163.com/api/song/lyric/v1?id={id}&lv=-1&kv=-1&tv=-1&yv=-1&ytv=-1&yrv=-1&rv=-1"
            );
            if let Some(raw) = get(client, url).and_then(|s| serde_json::from_str::<Value>(&s).ok())
            {
                if let Some(yrc) = raw["yrc"]["lyric"].as_str() {
                    let mut lyrics = timed(yrc);
                    if lyrics.lines.len() >= 2 {
                        lyrics.duration = ms;
                        return Some(lyrics);
                    }
                }
                if let Some(s) = raw["lrc"]["lyric"].as_str() {
                    let mut lyrics = parse(s);
                    if lyrics.lines.len() >= 2 {
                        lyrics.duration = ms;
                        return Some(lyrics);
                    }
                }
            }
            let raw: Value = serde_json::from_str(&get(
                client,
                format!("https://music.163.com/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1"),
            )?)
            .ok()?;
            raw["lrc"]["lyric"].as_str()?.to_string()
        }
    };
    let mut lyrics = parse(&lrc);
    lyrics.duration = ms;
    (lyrics.lines.len() >= 2).then_some(lyrics)
}
fn online(title: &str, artist: &str, duration: u64) -> Option<Lyrics> {
    let _apt = super::Apartment::new()?;
    let client = client()?;
    let qq = provider(&client, Source::Qq, title, artist, duration);
    if qq.as_ref().is_some_and(|l| !l.words.is_empty()) {
        return qq;
    }
    let net = provider(&client, Source::NetEase, title, artist, duration);
    if net.as_ref().is_some_and(|l| !l.words.is_empty()) {
        return net;
    }
    qq.or(net).or_else(|| {
        let url = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            escape(base(title))?,
            escape(base(artist))?
        );
        select(&get(&client, url)?, title, artist, duration).filter(|l| !l.lines.is_empty())
    })
}
pub(super) enum Outcome {
    Found(Lyrics),
    Miss,
    Offline,
}
pub(super) fn load(title: String, artist: String, duration: u64) -> mpsc::Receiver<Outcome> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.join("lyrics")));
        let result = match dir {
            Some(dir) => cache::lookup(&dir, &title, &artist, duration, || {
                online(&title, &artist, duration)
            }),
            None => Outcome::Offline,
        };
        let _ = tx.send(result);
    });
    rx
}
#[test]
fn aliases_and_versions() {
    assert_eq!(base("보여줄게 (给你看)"), "보여줄게");
    assert!(artists_match("AILEE", "Ailee (에일리)"));
    assert_ne!(norm("主角 (Live)"), norm("主角"));
    assert_ne!(norm("主角（伴奏版）"), norm("主角"));
    let data = serde_json::json!({"result":{"songs":[{"name":"主角","duration":257580,"artists":[{"name":"RYO凉夜"}]},{"name":"主角","duration":257550,"artists":[{"name":"马里奥"}]}]}});
    assert_eq!(
        search_result(Source::NetEase, &data, "主角", "马里奥", 257560)
            .unwrap()
            .1,
        257550
    );
    assert!(search_result(Source::NetEase, &data, "主角", "马里奥", 230000).is_none());
}
#[test]
#[ignore = "requires access to online lyric providers"]
fn online_coverage() {
    let _apt = super::Apartment::new().unwrap();
    let c = client().unwrap();
    for (title, artist, ms) in [
        ("主角", "马里奥", 257560),
        ("보여줄게 (给你看)", "Ailee (에일리)", 233813),
        ("Go Easy", "Dua Lipa", 191000),
        ("Creepin' up on You", "Darren Hayes", 0),
    ] {
        let qq = provider(&c, Source::Qq, title, artist, ms);
        if let Some(lyrics) = &qq
            && lyrics.qrc
        {
            let mut varied = 0;
            let mut gaps = 0;
            let mut longest = 0;
            for (&time, words) in &lyrics.words {
                if time < 20000 {
                    continue;
                }
                if words.windows(2).any(|pair| {
                    (pair[0].end - pair[0].start).abs_diff(pair[1].end - pair[1].start) > 60
                }) {
                    varied += 1
                }
                for w in words.windows(2) {
                    if w[1].start > w[0].end + 60 {
                        gaps += 1;
                        let m = lyrics.motion(w[0].end + 30, ms);
                        if m.index > 0
                            && lyrics.lines[m.index - 1].0 == time
                            && w[0].end > w[0].start
                        {
                            assert_eq!(m.to, w[0].to);
                            assert_eq!(m.fill, 1.);
                        }
                    }
                    longest = longest.max(w[1].end - w[1].start);
                }
            }
            eprintln!(
                "{title} after 20s: varied lines={varied}, gaps={gaps}, longest={longest} ms"
            );
        }
        let net = provider(&c, Source::NetEase, title, artist, ms);
        eprintln!(
            "{title}: QQ={} QRC={} NetEase={} YRC={}",
            qq.as_ref().map_or(0, |l| l.lines.len()),
            qq.as_ref().map_or(0, |l| l.words.len()),
            net.as_ref().map_or(0, |l| l.lines.len()),
            net.as_ref().map_or(0, |l| l.words.len())
        );
        let l = qq.or(net).or_else(|| online(title, artist, ms));
        assert!(l.is_some(), "{title}");
    }
}
#[test]
fn word_progress_and_gaps() {
    let l = timed("[1000,2000](1000,200,0)夜(1500,1000,0)风吹\n[3000,400](3000,400,0)来");
    assert_eq!(l.lines[0].1, "夜风吹");
    let m = l.motion(1100, 5000);
    assert_eq!((m.from, m.to, m.fill), (0, 1, 0.5));
    assert_eq!(l.motion(1350, 5000).fill, 1.);
    let m = l.motion(2000, 5000);
    assert_eq!((m.from, m.to, m.fill), (1, 3, 0.5));
    assert_eq!(l.motion(3050, 5000).index, 2);
    assert_eq!(l.motion(1100, 5000).index, 1);
    assert!(timed("[20,30](bad)无效").lines.is_empty());
}
#[test]
fn smooth_boundaries() {
    let l = parse("[00:01]甲\n[00:03]乙\n[00:05]丙");
    assert_eq!(l.motion(2000, 7000).fill, 0.5);
    let mut last = -1.;
    for ms in 2750..3250 {
        let m = l.motion(ms, 7000);
        let y = 1. - m.index as f32 + m.shift;
        if ms != 2750 {
            assert!((last - y).abs() < 0.005 && y <= last)
        }
        last = y;
    }
    assert_eq!(last, -1.);
    assert_eq!(l.motion(6000, 7000).fill, 0.5);
}
#[test]
fn timed_lines() {
    let l = parse(
        "\u{feff}[offset:100]\n[00:01.2][00:04.33]甲\n[00:02.123]乙\n[00:02.123]翻译\n[99:99]错",
    );
    assert_eq!(l.at(1099), ["", "", "甲"]);
    assert_eq!(l.at(2023), ["甲", "乙", "甲"]);
    assert_eq!(l.at(4230), ["乙", "甲", ""]);
}
#[test]
fn match_recording() {
    let data =
        r#"[{"trackName":"海","artistName":"林","duration":197,"syncedLyrics":"[00:01]潮"}]"#;
    assert!(select(data, "海", "林", 205000).is_none());
    assert!(select(data, "海", "李", 197000).is_none());
    assert_eq!(select(data, "海", "林", 196000).unwrap().at(1000)[1], "潮");
}
