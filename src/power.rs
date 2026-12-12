use std::ptr::{null, null_mut};
use windows_sys::{Win32::System::Performance::*, core::w};
pub struct PackagePower {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}
impl Drop for PackagePower {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
fn watts(mw: f64) -> Option<u16> {
    (mw.is_finite() && (1.0..=1000000.).contains(&mw)).then(|| (mw / 1000.).round() as u16)
}
impl PackagePower {
    pub fn open() -> Option<Self> {
        unsafe {
            let mut q = null_mut();
            if PdhOpenQueryW(null(), 0, &mut q) != 0 {
                return None;
            }
            let mut meter = Self {
                query: q,
                counter: null_mut(),
            };
            // Use package only. _Total also counts the individual cores.
            if PdhAddEnglishCounterW(
                q,
                w!(r"\Energy Meter(RAPL_Package0_PKG)\Power"),
                0,
                &mut meter.counter,
            ) != 0
            {
                return None;
            }
            PdhCollectQueryData(q);
            Some(meter)
        }
    }
    pub fn read(&mut self) -> Option<u16> {
        unsafe {
            let mut v = PDH_FMT_COUNTERVALUE::default();
            if PdhCollectQueryData(self.query) != 0
                || PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, null_mut(), &mut v)
                    != 0
                || v.CStatus > 1
            {
                return None;
            }
            watts(v.Anonymous.doubleValue)
        }
    }
}
#[test]
fn conversion() {
    assert_eq!(watts(50757.2), Some(51));
    for x in [f64::NAN, -2., 0., 1e9] {
        assert_eq!(watts(x), None);
    }
}
#[test]
#[ignore = "requires Windows CPU package energy meter"]
fn physical_meter() {
    let mut meter = PackagePower::open().unwrap();
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("CPU package {} W", meter.read().unwrap());
    }
}
