use super::{Lyrics, Word, escape, get};
use lyrics_crypto::decrypter::qrc::decrypter::decrypt_lyrics;
use serde_json::Value;
use windows::Web::Http::HttpClient;

// QRC places an absolute start and duration AFTER each syllable. Text can
// itself contain parentheses. Only consume numeric timing pairs.
fn line(s: &str) -> Option<(u64, String, Vec<Word>)> {
    let (header, mut rest) = s.trim_start().strip_prefix('[')?.split_once(']')?;
    let (start, length) = header.split_once(',')?;
    let start = start.parse::<u64>().ok()?;
    let end = start.checked_add(length.parse::<u64>().ok()?)?;
    if end > 86_400_000 || rest.len() > 8192 {
        return None;
    }
    let mut text = String::new();
    let mut words = Vec::<Word>::new();
    let mut from = 0;
    while let Some((pos, after, t, len)) = rest.match_indices('(').find_map(|(pos, _)| {
        let (tag, after) = rest[pos + 1..].split_once(')')?;
        let (t, len) = tag.split_once(',')?;
        Some((pos, after, t.parse::<u64>().ok()?, len.parse::<u64>().ok()?))
    }) {
        let token = &rest[..pos];
        rest = after;
        if token.is_empty() {
            continue;
        }
        let to = from + token.encode_utf16().count();
        if to > 512
            || t > end.saturating_add(2000)
            || t.saturating_add(2000) < start
            || words.last().is_some_and(|w| w.start > t)
        {
            return None;
        }
        words.push(Word {
            start: t,
            end: t.checked_add(len.max(1))?,
            from,
            to,
        });
        from = to;
        text.push_str(token);
    }
    if words.is_empty() || text.trim().is_empty() {
        return None;
    }
    if !rest.trim().is_empty() {
        text.push_str(rest);
        words.last_mut()?.to += rest.encode_utf16().count();
    }
    Some((start, text, words))
}
pub(super) fn parse(xml: &str) -> Lyrics {
    let content = xml.split_once("LyricContent=\"").map_or(xml, |(_, v)| {
        v.split_once("\"/>")
            .or_else(|| v.split_once("\" />"))
            .map_or(v, |s| s.0)
    });
    let content = content
        .replace("&#10;", "\n")
        .replace("&#13;", "\r")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&");
    let mut lyrics = Lyrics {
        qrc: true,
        ..Default::default()
    };
    for row in content.split(['\r', '\n']) {
        if let Some((time, text, words)) = line(row)
            && !lyrics.words.contains_key(&time)
        {
            lyrics.lines.push((time, text));
            lyrics.words.insert(time, words);
        }
    }
    lyrics.lines.sort_by_key(|v| v.0);
    lyrics
}
pub(super) fn fetch(client: &HttpClient, id: u64, mid: &str, ms: u64) -> Option<Lyrics> {
    let data = serde_json::json!({
        "comm":{"ct":24,"cv":0},
        "req":{"module":"music.musichallSong.PlayLyricInfo","method":"GetPlayLyricInfo",
               "param":{"songID":id,"songMID":mid,"qrc":1,"trans":0,"roma":0,"crypt":0,"lrc_t":0}}
    });
    let data = escape(&data.to_string())?;
    let raw: Value = serde_json::from_str(&get(
        client,
        format!("https://u.y.qq.com/cgi-bin/musicu.fcg?data={data}"),
    )?)
    .ok()?;
    let payload = &raw["req"]["data"];
    if payload["qrc"] != 1 || payload["songID"].as_u64().is_some_and(|v| v != id) {
        return None;
    }
    let encoded = payload["lyric"].as_str()?;
    if encoded.is_empty()
        || encoded.len() > 256_000
        || !encoded.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let xml = decrypt_lyrics(encoded)?;
    let mut lyrics = parse(&xml);
    lyrics.duration = ms;
    #[cfg(test)]
    eprintln!(
        "QRC: headers={} lines={} timed units={} first intervals={:?}",
        xml.matches('[').count(),
        lyrics.lines.len(),
        lyrics.words.values().map(Vec::len).sum::<usize>(),
        lyrics.words.values().find(|w| w.len() > 5).map(|w| w
            .iter()
            .take(5)
            .map(|v| (v.start, v.end - v.start))
            .collect::<Vec<_>>())
    );
    (lyrics.lines.len() >= 2 && lyrics.words.values().any(|w| w.len() > 1)).then_some(lyrics)
}
#[test]
fn syllable_boundaries() {
    let l = parse(
        "<Lyric_1 LyricContent=\"[ti:测试]\r\n[1000,2000]星(1000,100)光(1500,1200)\n[3000,600]🌙(3000,200)&amp;(3200,400)\"/>",
    );
    assert_eq!(l.lines[0].1, "星光");
    assert_eq!(l.lines[1].1, "🌙&");
    assert_eq!(l.motion(1050, 5000).fill, 0.5);
    assert_eq!(l.motion(1350, 5000).fill, 1.);
    let m = l.motion(2100, 5000);
    assert_eq!((m.from, m.to, m.fill), (1, 2, 0.5));
    assert_eq!(l.motion(3300, 5000).from, 2);
    assert!(line("[0,100]invalid").is_none());
}
