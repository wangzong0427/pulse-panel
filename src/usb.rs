//! VK03 only. HID feature reports and libusb-win32 bulk transport.
//! Protocol references and hardware identifiers are in outputs/protocol.md.
use pulse_panel::transport::{Panel, Stream};
use std::{
    io::{self, Write},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
    Foundation::*,
    Storage::FileSystem::*,
    System::{Diagnostics::ToolHelp::*, LibraryLoader::*},
};
type Result<T> = io::Result<T>;
fn err(s: &str) -> io::Error {
    io::Error::other(s)
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn check_owner() -> Result<()> {
    check_process("MythCool.exe")
}
fn check_process(target: &str) -> Result<()> {
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let h = Handle(h);
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(h.0, &mut p) == 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            let name =
                String::from_utf16_lossy(p.szExeFile.split(|&v| v == 0).next().unwrap_or_default());
            if name.eq_ignore_ascii_case(target) {
                return Err(err("MythCool 正在运行，请先从托盘退出它，再连接机箱屏。"));
            }
            if Process32NextW(h.0, &mut p) == 0 {
                if GetLastError() != ERROR_NO_MORE_FILES {
                    return Err(io::Error::last_os_error());
                }
                break;
            }
        }
        Ok(())
    }
}
pub(crate) struct Hid {
    h: Handle,
    len: usize,
}
fn valid_edid(e: &[u8; 128]) -> bool {
    e[..8] == [0, 255, 255, 255, 255, 255, 255, 0]
        && e.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0
        && (e[56] as usize + ((e[58] as usize & 240) << 4)) == 360
        && (e[59] as usize + ((e[61] as usize & 240) << 4)) == 960
        && e[54..126].chunks_exact(18).any(|r| {
            r[..5] == [0, 0, 0, 252, 0]
                && r[5..12] == *b"MCVKC03"
                && matches!(r[12], 0 | 10 | 13 | 32)
        })
}
impl Hid {
    fn open() -> Result<Self> {
        Self::device(false)
    }
    pub(crate) fn device(touch: bool) -> Result<Self> {
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let mut n = 0;
            if CM_Get_Device_Interface_List_SizeW(&mut n, &guid, null(), 0) != 0 {
                return Err(err("无法枚举 HID 接口"));
            }
            let mut paths = vec![0u16; n as usize];
            if CM_Get_Device_Interface_ListW(&guid, null(), paths.as_mut_ptr(), n, 0) != 0 {
                return Err(err("无法读取 HID 接口"));
            }
            let mut found = None;
            for path in paths.split(|&v| v == 0) {
                if !String::from_utf16_lossy(path)
                    .to_ascii_lowercase()
                    .contains(if touch {
                        "vid_374a&pid_a401"
                    } else {
                        "vid_345f&pid_9132&mi_00"
                    })
                {
                    continue;
                }
                let h = CreateFileW(
                    path.as_ptr(),
                    if touch {
                        GENERIC_READ
                    } else {
                        GENERIC_READ | GENERIC_WRITE
                    },
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    if touch { FILE_FLAG_OVERLAPPED } else { 0 },
                    null_mut(),
                );
                if h == INVALID_HANDLE_VALUE {
                    if touch {
                        return Err(io::Error::last_os_error());
                    }
                    continue;
                }
                let h = Handle(h);
                let mut data = 0;
                let mut caps = HIDP_CAPS::default();
                if !HidD_GetPreparsedData(h.0, &mut data) {
                    continue;
                }
                let ok = HidP_GetCaps(data, &mut caps);
                HidD_FreePreparsedData(data);
                let len = if touch {
                    caps.InputReportByteLength
                } else {
                    caps.FeatureReportByteLength
                };
                if ok == HIDP_STATUS_SUCCESS
                    && (if touch {
                        (31..=65).contains(&len)
                    } else {
                        (8..=65).contains(&len)
                    })
                {
                    if found.is_some() {
                        return Err(err("存在多个匹配的控制接口，已停止连接"));
                    }
                    found = Some(Self {
                        h,
                        len: len as usize,
                    });
                }
            }
            found.ok_or_else(|| err("未找到可用的 VK03 HID 控制接口"))
        }
    }
    pub(crate) fn report(&self, buf: &mut [u8; 65], stop: &Receiver<()>) -> Option<usize> {
        use windows_sys::Win32::System::IO::*;
        let mut op = OVERLAPPED::default();
        let mut n = 0;
        unsafe {
            // Exactly one operation per dedicated handle. Drain before freeing op or buf.
            if ReadFile(
                self.h.0,
                buf.as_mut_ptr(),
                self.len as u32,
                null_mut(),
                &mut op,
            ) == 0
                && GetLastError() != ERROR_IO_PENDING
            {
                return None;
            }
            loop {
                if GetOverlappedResultEx(self.h.0, &op, &mut n, 250, 0) != 0 {
                    return Some(n as usize);
                }
                if GetLastError() != WAIT_TIMEOUT
                    || stop.try_recv() != Err(std::sync::mpsc::TryRecvError::Empty)
                {
                    CancelIoEx(self.h.0, &op);
                    GetOverlappedResult(self.h.0, &op, &mut n, 1);
                    return None;
                }
            }
        }
    }
    fn send(&self, b: &[u8]) -> Result<()> {
        let mut v = [0u8; 65];
        let n = b.len().min(self.len - 1);
        if b[n..].iter().any(|&x| x != 0) {
            return Err(err("HID 报告长度不匹配"));
        }
        v[1..=n].copy_from_slice(&b[..n]);
        if unsafe { HidD_SetFeature(self.h.0, v.as_ptr().cast(), self.len as u32) } {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    fn read(&self, addr: u16) -> Result<[u8; 4]> {
        let [a, b] = addr.to_be_bytes();
        self.send(&[0xb5, a, b])?;
        let mut v = [0u8; 65];
        if !unsafe { HidD_GetFeature(self.h.0, v.as_mut_ptr().cast(), self.len as u32) } {
            return Err(io::Error::last_os_error());
        }
        Ok(v[self.len - 5..self.len - 1].try_into().unwrap())
    }
    fn verify(&self) -> Result<u8> {
        if self.read(0xf000)?[..3] != [0xb7, 0x16, 0x0a] {
            return Err(err("显示芯片不匹配"));
        }
        let port = self.read(0x30)?[1];
        if !matches!(port, 5 | 6) {
            return Err(err("视频端口不匹配"));
        }
        let mut e = [0; 128];
        for (i, b) in e.chunks_exact_mut(4).enumerate() {
            b.copy_from_slice(&self.read(0xc000 + i as u16 * 4)?)
        }
        if !valid_edid(&e) {
            return Err(err("面板型号、分辨率或 EDID 校验不匹配"));
        }
        Ok(port)
    }
    fn gate(&self, port: u8, on: bool) -> Result<()> {
        let (address, mask, set) = if port == 5 {
            (0xf507, 2, !on)
        } else {
            (0xf005, 16, on)
        };
        let old = self.read(address)?[0];
        let [a, b] = address.to_be_bytes();
        self.send(&[0xb6, a, b, if set { old | mask } else { old & !mask }])
    }
    fn command(&self, b: &[u8], reg: u16, ms: u64) -> Result<()> {
        self.send(b)?;
        std::thread::sleep(Duration::from_millis(ms));
        let start = Instant::now();
        while self.read(reg)?[0] != 0 {
            if start.elapsed() > Duration::from_millis(1500) {
                return Err(err("机箱屏响应超时"));
            }
            std::thread::sleep(Duration::from_millis(4))
        }
        Ok(())
    }
    fn init(&self, port: u8) -> Result<()> {
        self.command(&[166, 3, 3], 0xc558, 20)?;
        self.send(&[182, 0xde, 0xee, 1])?;
        self.command(&[166, 7, 1], 0xc454, 120)?;
        self.command(&[166, 5, 0], 0xc555, 20)?;
        self.gate(port, false)?;
        self.command(&[166, 1, 7, 128, 4, 56, 34, 0], 0xc555, 20)?;
        self.command(&[166, 2, 129, 0, 7, 128, 4, 56], 0xc557, 20)?;
        std::thread::sleep(Duration::from_millis(50));
        self.command(&[166, 1, 1, 104, 3, 192, 17, 0], 0xc555, 20)?;
        self.command(&[166, 2, 160, 0, 1, 104, 3, 192], 0xc557, 20)?;
        self.command(&[166, 4, 1], 0xc555, 20)
    }
}
#[repr(C)]
struct Bus {
    next: *mut Bus,
    prev: *mut Bus,
    path: [u8; 512],
    devices: *mut Device,
}
#[repr(C)]
struct Device {
    next: *mut Device,
    prev: *mut Device,
    path: [u8; 512],
    bus: *mut Bus,
    descriptor: [u8; 18],
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
type Interface = unsafe extern "C" fn(HANDLE, i32) -> i32;
type Bulk = unsafe extern "C" fn(HANDLE, i32, *const u8, i32, i32) -> i32;
struct Usb {
    _lib: Library,
    handle: HANDLE,
    release: Interface,
    close: unsafe extern "C" fn(HANDLE) -> i32,
    bulk: Bulk,
    hid: Hid,
    port: u8,
    enabled: bool,
}
impl Drop for Usb {
    fn drop(&mut self) {
        unsafe {
            (self.release)(self.handle, 3);
            (self.close)(self.handle);
        }
    }
}
impl Usb {
    fn open() -> Result<Self> {
        unsafe {
            check_owner()?;
            let lib = LoadLibraryExW(
                windows_sys::w!("libusb0.dll"),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if lib.is_null() {
                return Err(err("缺少原厂 libusb0 驱动"));
            }
            let lib = Library(lib);
            macro_rules! api {
                ($name:literal,$t:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(
                        GetProcAddress(lib.0, concat!($name, "\0").as_ptr())
                            .ok_or_else(|| err("libusb0 版本不兼容"))?,
                    )
                };
            }
            let release = api!("usb_release_interface", Interface);
            let close = api!("usb_close", unsafe extern "C" fn(HANDLE) -> i32);
            let bulk = api!("usb_bulk_write", Bulk);
            let claim = api!("usb_claim_interface", Interface);
            let open = api!("usb_open", unsafe extern "C" fn(*mut Device) -> HANDLE);
            api!("usb_init", unsafe extern "C" fn())();
            api!("usb_find_busses", unsafe extern "C" fn() -> i32)();
            api!("usb_find_devices", unsafe extern "C" fn() -> i32)();
            let mut bus = api!("usb_get_busses", unsafe extern "C" fn() -> *mut Bus)();
            let mut target: *mut Device = null_mut();
            while !bus.is_null() {
                let mut dev = (*bus).devices;
                while !dev.is_null() {
                    let desc = (*dev).descriptor;
                    if desc[8..12] == [0x5f, 0x34, 0x32, 0x91] {
                        if !target.is_null() {
                            return Err(err("检测到多个同型号屏幕"));
                        }
                        target = dev;
                    }
                    dev = (*dev).next;
                }
                bus = (*bus).next;
            }
            if target.is_null() {
                return Err(err("未找到 VK03 视频接口，请检查 USB 连接和驱动"));
            }
            let hid = Hid::open()?;
            let handle = open(target);
            if handle.is_null() {
                return Err(err("视频接口打开失败"));
            }
            if claim(handle, 3) < 0 {
                close(handle);
                return Err(err("视频接口被占用"));
            }
            let mut u = Self {
                _lib: lib,
                handle,
                release,
                close,
                bulk,
                hid,
                port: 0,
                enabled: false,
            };
            u.port = u.hid.verify()?;
            check_owner()?;
            Ok(u)
        }
    }
}
impl Write for Usb {
    fn write(&mut self, b: &[u8]) -> Result<usize> {
        let n = unsafe { (self.bulk)(self.handle, 4, b.as_ptr(), b.len() as i32, 1500) };
        if n <= 0 || n as usize > b.len() {
            return Err(err("USB 帧传输失败"));
        }
        Ok(n as usize)
    }
    fn flush(&mut self) -> Result<()> {
        unsafe {
            (self.bulk)(self.handle, 4, null(), 0, 500);
        }
        Ok(())
    }
}
impl Panel for Usb {
    fn present(&mut self, b: [u8; 8]) -> Result<()> {
        self.hid.send(&b)?;
        if !self.enabled {
            self.hid.gate(self.port, true)?;
            self.hid.command(&[166, 5, 1], 0xc555, 20)?;
            self.enabled = true;
        }
        Ok(())
    }
}
fn stream(rx: &Receiver<Vec<u8>>, tx: &Sender<String>, hwnd: usize) -> Result<()> {
    let mut u = Usb::open()?;
    let Ok(first) = rx.recv() else { return Ok(()) };
    if tx.send("已核对 MCVKC03，正在初始化…".into()).is_err() {
        return Ok(());
    }
    let mut stream = Stream::default();
    if let Err(e) = u
        .hid
        .init(u.port)
        .and_then(|_| stream.submit(&mut u, &first))
    {
        let _ = u.hid.gate(u.port, true);
        let _ = u.hid.command(&[166, 5, 1], 0xc555, 20);
        return Err(e);
    }
    let _ = tx.send("已连接 MCVKC03   ·   正在同步画面".into());
    let _touch = crate::touch::listen(hwnd);
    for frame in rx {
        check_owner()?;
        stream.submit(&mut u, &frame)?;
    }
    Ok(())
}
pub fn start(rx: Receiver<Vec<u8>>, tx: Sender<String>, hwnd: usize) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        let _ = tx.send("连接尚未释放，请稍后重试".into());
        return;
    }
    let r = stream(&rx, &tx, hwnd);
    BUSY.store(false, Ordering::Release);
    if let Err(e) = r {
        let _ = tx.send(format!("本地预览   ·   {e}"));
    }
}
#[test]
#[ignore = "requires VK03 touch device"]
fn open_digitizer() {
    let d = Hid::device(true).unwrap();
    eprintln!("report={}", d.len);
}
#[test]
fn edid_guard() {
    let mut e = [0; 128];
    e[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    e[56] = 104;
    e[58] = 16;
    e[59] = 192;
    e[61] = 48;
    e[75] = 252;
    e[77..84].copy_from_slice(b"MCVKC03");
    e[127] = 0u8.wrapping_sub(e.iter().fold(0u8, |x, y| x.wrapping_add(*y)));
    assert!(valid_edid(&e));
    e[77] += 1;
    e[127] = e[127].wrapping_sub(1);
    assert!(!valid_edid(&e));
}

#[test]
fn process_guard() {
    let path = std::env::current_exe().unwrap();
    let me = path.file_name().unwrap().to_str().unwrap();
    assert!(
        check_process(me)
            .unwrap_err()
            .to_string()
            .contains("MythCool")
    );
    assert!(check_process("pulse.no.such.process.3295.exe").is_ok());
}
