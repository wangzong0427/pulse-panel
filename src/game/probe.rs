//! Optional end-to-end test. Submit real DXGI frames to a hidden D3D11 WARP window.
use super::{Mapping, STOP, run, unpack};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::Ordering::SeqCst,
    time::Duration,
};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};
type Obj = *mut c_void;
#[repr(C)]
struct SwapChainDesc {
    mode: [u32; 7],
    sample: [u32; 2],
    usage: u32,
    count: u32,
    window: Obj,
    windowed: i32,
    effect: u32,
    flags: u32,
}
#[link(name = "d3d11")]
unsafe extern "system" {
    fn D3D11CreateDeviceAndSwapChain(
        adapter: Obj,
        driver: u32,
        module: Obj,
        flags: u32,
        levels: *const u32,
        count: u32,
        sdk: u32,
        desc: *const SwapChainDesc,
        chain: *mut Obj,
        device: *mut Obj,
        level: *mut u32,
        context: *mut Obj,
    ) -> i32;
}
#[test]
#[ignore = "requires ETW session rights and D3D11"]
fn live_session() {
    let pid = std::process::id();
    let map = Mapping::open(pid, true).unwrap();
    let shared = map.shared();
    shared.target.store(pid.into(), SeqCst);
    let helper = std::thread::spawn(move || run(pid, || {}));
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            w!("STATIC"),
            null(),
            WS_POPUP,
            0,
            0,
            64,
            64,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        let desc = SwapChainDesc {
            mode: [64, 64, 0, 1, 28, 0, 0],
            sample: [1, 0],
            usage: 32,
            count: 1,
            window: hwnd,
            windowed: 1,
            effect: 0,
            flags: 0,
        };
        let mut chain = null_mut();
        let hr = D3D11CreateDeviceAndSwapChain(
            null_mut(),
            5,
            null_mut(),
            0,
            null(),
            0,
            7,
            &desc,
            &mut chain,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        assert_eq!(hr, 0);
        let vtable = *chain.cast::<*const Obj>();
        // IDXGISwapChain::Present and IUnknown::Release.
        let present: unsafe extern "system" fn(Obj, u32, u32) -> i32 =
            std::mem::transmute(*vtable.add(8));
        let release: unsafe extern "system" fn(Obj) -> u32 = std::mem::transmute(*vtable.add(2));
        for i in 0..240 {
            if helper.is_finished() {
                break;
            }
            assert!(present(chain, 0, 0) >= 0);
            std::thread::sleep(Duration::from_millis(if i % 50 == 0 { 65 } else { 10 }));
        }
        release(chain);
        DestroyWindow(hwnd);
    }
    std::thread::sleep(Duration::from_millis(750));
    let result = unpack(shared.reading.load(SeqCst));
    shared.target.store(0, SeqCst);
    std::thread::sleep(Duration::from_millis(800));
    let idle = shared.reading.load(SeqCst);
    shared.target.store(STOP, SeqCst);
    helper.join().unwrap().unwrap();
    assert_eq!(idle, 0);
    let f = result.expect("expected live DXGI frames");
    println!("{f:?}");
    assert!(f.current > 0 && f.average > 0 && f.low.is_some_and(|low| low < f.average));
}
