use super::{Lyrics, Outcome, local};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

const LIMIT: u64 = 2_000_000;
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Hash)]
struct Key {
    version: u8,
    title: String,
    artist: String,
    duration: u64,
}
impl Key {
    fn file(&self) -> String {
        let mut hash = DefaultHasher::new();
        self.hash(&mut hash);
        format!("{:016x}.json", hash.finish())
    }
}

fn valid(l: &Lyrics) -> bool {
    !l.lines.is_empty()
        && l.lines.windows(2).all(|pair| pair[0].0 <= pair[1].0)
        && l.lines.iter().all(|(ms, text)| {
            if text.trim().is_empty() || text.len() > 8192 {
                return false;
            }
            let Some(words) = l.words.get(ms) else {
                return !l.qrc;
            };
            let len = text.encode_utf16().count();
            !words.is_empty()
                && words
                    .iter()
                    .all(|w| w.start < w.end && w.from < w.to && w.to <= len)
                && words
                    .windows(2)
                    .all(|p| p[0].start <= p[1].start && p[0].to == p[1].from)
        })
}
fn read(path: &Path, key: &Key, offline: bool) -> Option<Lyrics> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let (saved, l): (Key, Lyrics) = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if &saved != key || !valid(&l) {
        return None;
    }
    // Recheck fallback sources periodically in case QQ has added QRC.
    if !offline && !l.qrc && meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(86400) {
        return None;
    }
    Some(l)
}
fn save(path: &Path, key: &Key, l: &Lyrics) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if !valid(l) {
        return Ok(());
    }
    let data = serde_json::to_vec(&(key, l))?;
    if data.len() as u64 > LIMIT {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(&data);
    drop(file);
    let result = result.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(super) fn lookup(
    dir: &Path,
    title: &str,
    artist: &str,
    duration: u64,
    fetch: impl FnOnce() -> Option<Lyrics>,
) -> Outcome {
    if let Some(l) = local(dir, title, artist) {
        return Outcome::Found(l);
    }
    if title.is_empty() || artist.is_empty() {
        return Outcome::Offline;
    }
    let key = Key {
        version: 1,
        title: title.into(),
        artist: artist.into(),
        duration,
    };
    let path = dir.join("cache").join(key.file());
    let offline = dir.join("offline").exists();
    if let Some(l) = read(&path, &key, offline) {
        return Outcome::Found(l);
    }
    if offline {
        return Outcome::Offline;
    }
    let Some(l) = fetch().filter(|l| !l.lines.is_empty()) else {
        return Outcome::Miss;
    };
    // A read-only install must still display a successful online result.
    let _ = save(&path, &key, &l);
    Outcome::Found(l)
}

#[test]
fn disk_round_trip() {
    let temp = std::env::temp_dir().join(format!(
        "pulse-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&temp).unwrap();
    let sample = || {
        Some(super::qrc::parse(
            "[1000,500]山(1000,100)海(1250,250)\n[2000,100]风(2000,100)",
        ))
    };
    assert!(matches!(
        lookup(&temp, "歌", "甲", 3000, || None),
        Outcome::Miss
    ));
    assert!(!temp.join("cache").exists());
    assert!(matches!(
        lookup(&temp, "歌", "甲", 3000, sample),
        Outcome::Found(_)
    ));
    let Outcome::Found(hit) = lookup(&temp, "歌", "甲", 3000, || panic!("unexpected request"))
    else {
        panic!()
    };
    assert_eq!(hit.timing(), "QRC");
    assert_eq!(hit.motion(1050, 3000).fill, 0.5);
    assert!(matches!(
        lookup(&temp, "歌", "乙", 3000, || None),
        Outcome::Miss
    ));
    assert!(matches!(
        lookup(&temp, "歌", "甲", 9000, || None),
        Outcome::Miss
    ));
    let file = fs::read_dir(temp.join("cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&file, b"{").unwrap();
    assert!(matches!(
        lookup(&temp, "歌", "甲", 3000, sample),
        Outcome::Found(_)
    ));
    fs::write(temp.join("offline"), "").unwrap();
    assert!(matches!(
        lookup(&temp, "歌", "甲", 3000, || panic!()),
        Outcome::Found(_)
    ));
    assert!(matches!(
        lookup(&temp, "别的歌", "甲", 3000, || panic!()),
        Outcome::Offline
    ));
    fs::write(temp.join("歌.lrc"), "[00:01]本地").unwrap();
    let Outcome::Found(user) = lookup(&temp, "歌", "甲", 3000, || panic!()) else {
        panic!()
    };
    assert_eq!(user.at(1000)[1], "本地");
    fs::remove_dir_all(temp).unwrap();
}
