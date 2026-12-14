mod foreground;
mod stats;
mod trace;
use crate::metrics::Fps;
use std::{
    io,
    ptr::null,
    sync::atomic::{AtomicU64, Ordering::SeqCst},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Memory::*, SystemInformation::*, Threading::*},
};

// The UI owns the mapping and chooses the foreground PID. The helper only
// publishes packed statistics and a heartbeat, never raw event payloads.
#[repr(C)]
struct Shared {
    target: AtomicU64,
    reading: AtomicU64,
    heartbeat: AtomicU64,
}
const STOP: u64 = u64::MAX;
struct Mapping(MEMORY_MAPPED_VIEW_ADDRESS, HANDLE);
impl Mapping {
    fn open(pid: u32, create: bool) -> io::Result<Self> {
        let name: Vec<_> = format!("Local\\PulsePanel.FPS.{pid}\0")
            .encode_utf16()
            .collect();
        let size = size_of::<Shared>();
        unsafe {
            let h = if create {
                let h = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    null(),
                    PAGE_READWRITE,
                    0,
                    size as u32,
                    name.as_ptr(),
                );
                if !h.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(h);
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                h
            } else {
                OpenFileMappingW(FILE_MAP_WRITE, 0, name.as_ptr())
            };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let view = MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, size);
            let err = io::Error::last_os_error();
            if view.Value.is_null() {
                CloseHandle(h);
                return Err(err);
            }
            // Only the creator needs a handle to keep the name available.
            if !create {
                CloseHandle(h);
                return Ok(Self(view, std::ptr::null_mut()));
            }
            Ok(Self(view, h))
        }
    }
    fn shared(&self) -> &Shared {
        unsafe { &*self.0.Value.cast::<Shared>() }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
            if !self.1.is_null() {
                CloseHandle(self.1);
            }
        }
    }
}
fn pack(f: Fps) -> u64 {
    f.current as u64 | ((f.average as u64) << 16) | ((f.low.unwrap_or(0) as u64) << 32)
}
fn unpack(bits: u64) -> Option<Fps> {
    let low = (bits >> 32) as u16;
    (bits != 0).then_some(Fps {
        current: bits as u16,
        average: (bits >> 16) as u16,
        low: (low != 0).then_some(low),
    })
}
#[derive(Default)]
pub struct Monitor(Option<(Mapping, Instant)>);
impl Monitor {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn start(&mut self, launch: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let mapping = Mapping::open(std::process::id(), true)?;
        // The UAC prompt can stay open longer than the helper startup timeout.
        launch()?;
        self.0 = Some((mapping, Instant::now()));
        Ok(())
    }
    pub fn stop(&mut self) {
        if let Some((m, _)) = self.0.take() {
            m.shared().target.store(STOP, SeqCst);
        }
    }
    pub fn pause(&self) {
        if let Some((m, _)) = &self.0 {
            m.shared().target.store(0, SeqCst);
        }
    }
    pub fn sample(&mut self) -> Option<Fps> {
        let (m, started) = self.0.as_ref()?;
        let s = m.shared();
        let beat = s.heartbeat.load(SeqCst);
        if beat == STOP
            || (beat == 0 && started.elapsed().as_secs() > 10)
            || (beat != 0 && unsafe { GetTickCount64() }.saturating_sub(beat) > 4000)
        {
            self.stop();
            return None;
        }
        let pid = foreground::target() as u64;
        if s.target.swap(pid, SeqCst) != pid || pid == 0 {
            return None;
        }
        unpack(s.reading.load(SeqCst))
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn micros() -> i64 {
    let mut ft = FILETIME::default();
    unsafe {
        GetSystemTimePreciseAsFileTime(&mut ft);
    }
    (((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64) / 10
}
pub fn run(pid: u32, on_ready: impl FnOnce()) -> io::Result<()> {
    let mapping = Mapping::open(pid, false)?;
    let s = mapping.shared();
    let parent = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if parent.is_null() {
        return Err(io::Error::last_os_error());
    }
    on_ready();
    let ctx = trace::Consumer::default();
    let result = std::thread::scope(|scope| -> io::Result<()> {
        let session = trace::Trace::start(&ctx)?;
        let reader = session.reader();
        let worker = scope.spawn(move || trace::consume(reader));
        let mut capturing = 0;
        while !worker.is_finished() {
            let target = s.target.load(SeqCst);
            if target == STOP {
                break;
            }
            let target = target as u32;
            if target != capturing {
                session.capture(target)?;
                capturing = target;
            }
            {
                let mut frames = ctx.frames.lock().unwrap();
                frames.target(target);
                let value = frames.read(micros()).map_or(0, pack);
                s.reading.store(value, SeqCst);
                s.heartbeat.store(unsafe { GetTickCount64() }, SeqCst);
            }
            if unsafe { WaitForSingleObject(parent, 500) } != WAIT_TIMEOUT {
                break;
            }
        }
        drop(session);
        Ok(())
    });
    s.heartbeat.store(STOP, SeqCst);
    unsafe {
        CloseHandle(parent);
    }
    result
}
#[test]
fn ipc_roundtrip() {
    let f = Fps {
        current: 144,
        average: 138,
        low: Some(96),
    };
    let mut m = Monitor::default();
    assert!(
        m.start(|| Err(io::ErrorKind::PermissionDenied.into()))
            .is_err()
    );
    assert!(!m.active());
    m.start(|| Ok(())).unwrap();
    let child = Mapping::open(std::process::id(), false).unwrap();
    child.shared().reading.store(pack(f), SeqCst);
    assert_eq!(
        unpack(m.0.as_ref().unwrap().0.shared().reading.load(SeqCst)),
        Some(f)
    );
    m.stop();
    assert_eq!(child.shared().target.load(SeqCst), STOP);
}
#[cfg(test)]
mod probe;
