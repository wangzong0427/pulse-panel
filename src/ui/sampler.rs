use pulse_panel::{
    live::Live,
    metrics::{Metrics, Snapshot},
};
use std::{io, sync::mpsc, thread, time::Duration};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub(super) const READY: u32 = WM_APP + 23;

// Only the worker owns the NVML and PDH handles. One request may be in
// flight, so a slow driver never builds up a queue of overdue samples.
pub(super) struct Sampler {
    requests: mpsc::SyncSender<usize>,
    results: mpsc::Receiver<Snapshot>,
    pending: bool,
}
impl Sampler {
    pub fn start() -> io::Result<(Self, Snapshot)> {
        let (requests, rx) = mpsc::sync_channel::<usize>(1);
        let (tx, results) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("hardware".into())
            .spawn(move || {
                let mut live = Live::default();
                thread::sleep(Duration::from_millis(110));
                if tx.send(live.sample()).is_err() {
                    return;
                }
                while let Ok(hwnd) = rx.recv() {
                    if tx.send(live.sample_staggered()).is_err() {
                        break;
                    }
                    unsafe {
                        PostMessageW(hwnd as _, READY, 0, 0);
                    }
                }
            })?;
        // Before creating the window, the first sample also tells us whether
        // to start the CPU sensor with the FPS helper in the same UAC prompt.
        let initial = results.recv().map_err(io::Error::other)?;
        Ok((
            Self {
                requests,
                results,
                pending: false,
            },
            initial,
        ))
    }
    pub fn request(&mut self, hwnd: usize) -> bool {
        if self.pending || self.requests.try_send(hwnd).is_err() {
            return false;
        }
        self.pending = true;
        true
    }
    pub fn take(&mut self) -> Option<Snapshot> {
        let snapshot = self.results.try_recv().ok()?;
        self.pending = false;
        Some(snapshot)
    }
}

#[test]
fn slow_sampling_coalesces_requests_without_blocking() {
    use pulse_panel::metrics::Demo;
    let (requests, rx) = mpsc::sync_channel(1);
    let (tx, results) = mpsc::sync_channel(1);
    let mut sampler = Sampler {
        requests,
        results,
        pending: false,
    };
    assert!(sampler.request(1));
    assert_eq!(rx.try_recv(), Ok(1));
    for _ in 0..10 {
        assert!(!sampler.request(2));
        assert!(sampler.take().is_none());
    }
    assert!(rx.try_recv().is_err());
    tx.send(Demo.sample()).unwrap();
    assert!(!sampler.request(3));
    assert!(rx.try_recv().is_err());
    assert!(sampler.take().is_some());
    assert!(sampler.request(4));
    assert_eq!(rx.try_recv(), Ok(4));
    drop(sampler);
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}
