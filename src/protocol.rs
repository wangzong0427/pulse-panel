// Offline MCVKC03 codec. See protocol.md for sources and validation limits.
pub const W: usize = 360;
pub const H: usize = 960;
pub const LEN: usize = W * H * 3 + 16;
pub const CHUNK: usize = 0x80000;

pub fn frame(bgr: &[u8], out: &mut [u8]) -> Result<(), &'static str> {
    if bgr.len() != LEN - 16 || out.len() != LEN {
        return Err("invalid frame size");
    }
    out[..8].copy_from_slice(&[255, 0, 0, 0, 0, 0x16, 0x83, 0xc0]);
    for (d, s) in out[8..LEN - 8].iter_mut().zip(bgr) {
        *d = (*s).min(254);
    }
    out[LEN - 8..].copy_from_slice(&[255, 192, 0, 0, 0, 0, 0, 0]);
    Ok(())
}

// Advance only after successfully transmitting the trigger.
pub fn trigger(frames_sent: u64) -> [u8; 8] {
    [0xa6, 0, 1 ^ (frames_sent as u8 & 1), 100, 0, 0, 0, 0]
}

pub fn contact(report: &[u8]) -> Option<(bool, u8, u16, u16)> {
    let data = match report {
        raw if raw.len() == 31 => raw,
        [1, rest @ ..] if rest.len() >= 6 => rest,
        _ => return None,
    };
    let x = u16::from_le_bytes([data[2], data[3]]);
    let y = u16::from_le_bytes([data[4], data[5]]);
    (x <= 4096 && y <= 4096).then_some((data[0] & 1 != 0, data[1], x, y))
}

#[test]
fn format() {
    let mut out = vec![0; LEN];
    let mut src = vec![255; W * H * 3];
    src[..3].copy_from_slice(&[1, 2, 3]);
    frame(&src, &mut out).unwrap();
    assert_eq!(&out[..12], &[255, 0, 0, 0, 0, 22, 131, 192, 1, 2, 3, 254]);
    assert_eq!(&out[1036808..], &[255, 192, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        out.chunks(CHUNK).map(|c| c.len()).collect::<Vec<_>>(),
        [524288, 512528]
    );
    assert!(frame(&src[1..], &mut out).is_err());
}
#[test]
fn flip() {
    assert_eq!([trigger(0)[2], trigger(1)[2], trigger(2)[2]], [1, 0, 1]);
}
#[test]
fn touch() {
    let mut v = [0; 32];
    v[..7].copy_from_slice(&[1, 1, 7, 0, 16, 0, 8]);
    assert_eq!(contact(&v), Some((true, 7, 4096, 2048)));
    assert_eq!(contact(&v[1..]), contact(&v));
    v[3] = 1;
    assert!(contact(&v).is_none());
    assert!(contact(&[]).is_none());
}
