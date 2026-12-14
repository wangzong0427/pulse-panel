use crate::metrics::*;
use std::{ffi::c_void, ptr::null};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::*, Power::*, SystemInformation::*, Threading::GetSystemTimes},
};
type Dev = *mut c_void;
struct Nvidia {
    lib: HMODULE,
    device: Dev,
}
macro_rules! call {
 ($h:expr,$s:literal,$ty:ty,$($arg:expr),*)=>{{
 let f=GetProcAddress($h,concat!($s,"\0").as_ptr())?;
 let status=std::mem::transmute::<unsafe extern "system" fn()->isize,$ty>(f)($($arg),*);
 (status==0).then_some(())?
 }}
}
impl Nvidia {
    fn open() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(
                windows_sys::w!("nvml.dll"),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if lib.is_null() {
                return None;
            }
            let mut n = Self {
                lib,
                device: std::ptr::null_mut(),
            };
            call!(lib, "nvmlInit_v2", unsafe extern "C" fn() -> i32,);
            call!(
                lib,
                "nvmlDeviceGetHandleByIndex_v2",
                unsafe extern "C" fn(u32, *mut Dev) -> i32,
                0,
                &mut n.device
            );
            Some(n)
        }
    }
    fn query(&self, key: u8) -> Option<u32> {
        unsafe {
            let mut v = 0;
            let d = self.device;
            type Two = unsafe extern "C" fn(Dev, *mut u32) -> i32;
            type Three = unsafe extern "C" fn(Dev, u32, *mut u32) -> i32;
            match key {
                0 => call!(self.lib, "nvmlDeviceGetTemperature", Three, d, 0, &mut v),
                1 => call!(self.lib, "nvmlDeviceGetPowerUsage", Two, d, &mut v),
                2 => call!(self.lib, "nvmlDeviceGetClockInfo", Three, d, 0, &mut v),
                _ => {
                    let mut rates = [0u32; 2];
                    call!(
                        self.lib,
                        "nvmlDeviceGetUtilizationRates",
                        Two,
                        d,
                        rates.as_mut_ptr()
                    );
                    v = rates[0]
                }
            }
            Some(v)
        }
    }
}
impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            if let Some(f) = GetProcAddress(self.lib, c"nvmlShutdown".as_ptr().cast()) {
                std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "C" fn() -> i32,
                >(f)();
            }
            FreeLibrary(self.lib);
        }
    }
}
fn ticks() -> Option<(u64, u64)> {
    let mut a = FILETIME::default();
    let mut b = a;
    let mut c = a;
    let n = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    (unsafe { GetSystemTimes(&mut a, &mut b, &mut c) } != 0).then(|| (n(a), n(b) + n(c)))
}
fn frequency() -> Option<u16> {
    let mut sys = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut sys) };
    let mut cores = vec![PROCESSOR_POWER_INFORMATION::default(); sys.dwNumberOfProcessors as usize];
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            null(),
            0,
            cores.as_mut_ptr().cast(),
            std::mem::size_of_val(&cores[..]) as u32,
        )
    };
    if status != 0 {
        return None;
    }
    cores
        .iter()
        .map(|c| c.CurrentMhz as u16)
        .max()
        .filter(|f| *f != 0)
}
pub struct Live {
    network: crate::network::Network,
    pub game: crate::game::Monitor,
    meter: Option<crate::power::PackagePower>,
    gpu: Option<Nvidia>,
    prev: Option<(u64, u64)>,
    cpu_hist: Vec<u8>,
    gpu_hist: Vec<u8>,
}
impl Default for Live {
    fn default() -> Self {
        Self {
            network: Default::default(),
            game: Default::default(),
            gpu: Nvidia::open(),
            meter: crate::power::PackagePower::open(),
            prev: ticks(),
            cpu_hist: vec![],
            gpu_hist: vec![],
        }
    }
}
fn append(h: &mut Vec<u8>, v: Option<u8>) -> Vec<u8> {
    if let Some(v) = v {
        if h.len() >= 60 {
            h.remove(0);
        }
        h.push(v)
    } else {
        h.clear()
    }
    h.clone()
}
impl Metrics for Live {
    fn sample(&mut self) -> Snapshot {
        self.collect(|| {})
    }
}
impl Live {
    // Run only on the sampling thread. Keep the one-shot snapshot path fast.
    pub fn sample_staggered(&mut self) -> Snapshot {
        self.collect(|| std::thread::sleep(std::time::Duration::from_millis(50)))
    }
    fn collect(&mut self, gap: impl Fn()) -> Snapshot {
        let t = ticks();
        let load = self.prev.zip(t).and_then(|((i0, t0), (i, t))| {
            let dt = t.checked_sub(t0)?;
            if dt == 0 {
                return None;
            }
            Some((100 * dt.saturating_sub(i.saturating_sub(i0)) / dt) as u8)
        });
        self.prev = t;
        let cpu = Sensor {
            temp: crate::temperature::read(),
            watts: self.meter.as_mut().and_then(|m| m.read()),
            load,
            mhz: frequency(),
            history: append(&mut self.cpu_hist, load),
        };
        gap();
        let query = |k| self.gpu.as_ref()?.query(k);
        let g = query(3).map(|v| v.min(100) as u8);
        let gpu = Sensor {
            temp: query(0).map(|v| v as u8),
            watts: query(1).map(|v| ((v + 500) / 1000) as u16),
            mhz: query(2).map(|v| v as u16),
            load: g,
            history: append(&mut self.gpu_hist, g),
        };
        gap();
        let mut time = SYSTEMTIME::default();
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe {
            GetLocalTime(&mut time);
            GlobalMemoryStatusEx(&mut mem);
        }
        let gb = 1073741824.;
        let day = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][time.wDayOfWeek as usize];
        let month = [
            "", "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ][time.wMonth as usize];
        Snapshot {
            cpu,
            gpu,
            memory_gb: (
                ((mem.ullTotalPhys - mem.ullAvailPhys) as f32 / gb),
                mem.ullTotalPhys as f32 / gb,
            ),
            network: self.network.sample(),
            fps: self.game.sample(),
            clock: format!("{:02}:{:02}", time.wHour, time.wMinute),
            date: format!("{day}   /   {month} {:02}", time.wDay),
        }
    }
}
