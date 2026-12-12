use std::{fs, io, path::PathBuf};
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Settings {
    pub theme: u8,
    pub flip: bool,
    pub brightness: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: 0,
            flip: false,
            brightness: 100,
        }
    }
}
impl Settings {
    pub fn colors(self) -> (u32, u32) {
        match self.theme {
            1 => (0x79baff, 0xbb9aff),
            2 => (0xf5f5f5, 0xc3c9cf),
            _ => (0xff814c, 0x50dfcd),
        }
    }
    fn file() -> io::Result<PathBuf> {
        Ok(std::env::current_exe()?.with_extension("ini"))
    }
    fn parse(s: &str) -> Option<Self> {
        let mut fields = s.split_whitespace();
        let theme = fields.next()?.parse().ok()?;
        let flip = fields.next()?.parse().ok()?;
        let brightness = fields.next()?.parse().ok()?;
        (theme <= 2 && (10..=100).contains(&brightness)).then_some(Self {
            theme,
            flip,
            brightness,
        })
    }
    pub fn load() -> Self {
        Self::file()
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default()
    }
    pub fn save(self) -> io::Result<()> {
        fs::write(
            Self::file()?,
            format!("{} {} {}\n", self.theme, self.flip, self.brightness),
        )
    }
}
#[test]
fn options() {
    assert!(Settings::parse("3 false 100").is_none());
    assert!(Settings::parse("2 true 5").is_none());
    assert_eq!(Settings::parse("1 true 65").unwrap().colors().0, 0x79baff);
}
