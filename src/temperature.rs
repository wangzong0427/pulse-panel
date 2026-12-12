use windows_sys::{
    Win32::{Foundation::CloseHandle, System::Memory::*},
    core::w,
};
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount() -> u32;
}

fn decode(sample: u64, now: u32) -> Option<u8> {
    let age = now.wrapping_sub((sample >> 32) as u32);
    let t = sample as u32;
    (age <= 4500 && (1..=120).contains(&t)).then_some(t as u8)
}
pub fn read() -> Option<u8> {
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ, 0, w!(r"Local\PulsePanel.GbtCpu.v1"));
        if h.is_null() {
            return None;
        }
        let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 8);
        CloseHandle(h);
        if view.Value.is_null() {
            return None;
        }
        let sample = std::ptr::read_volatile(view.Value.cast::<u64>());
        UnmapViewOfFile(view);
        decode(sample, GetTickCount())
    }
}
#[test]
fn rejects_stale_samples() {
    let s = (2000u64 << 32) | 59;
    assert_eq!(decode(s, 3400), Some(59));
    assert_eq!(decode(s, 7000), None);
    assert_eq!(decode(0, 1), None);
    assert_eq!(
        decode((u64::from(u32::MAX - 100) << 32) | 52, 200),
        Some(52)
    );
    assert_eq!(decode((20 << 32) | 256, 200), None);
}
