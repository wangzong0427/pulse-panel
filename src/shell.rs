use std::{io, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};
pub const TRAY: u32 = WM_APP + 20;
pub const RESTORE: u32 = WM_APP + 21;
const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE: PCWSTR = w!("PulsePanel");
fn cmd() -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let path = std::env::current_exe()?;
    let mut v = vec![34];
    v.extend(path.as_os_str().encode_wide());
    v.extend("\" --tray\0".encode_utf16());
    Ok(v)
}
fn value() -> io::Result<Option<Vec<u16>>> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        let mut size = (buf.len() * 2) as u32;
        match RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            VALUE,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        ) {
            ERROR_FILE_NOT_FOUND => Ok(None),
            0 => {
                buf.truncate(size as usize / 2);
                Ok(Some(buf))
            }
            e => Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
}
pub fn enabled() -> bool {
    matches!((value(),cmd()),(Ok(Some(v)),Ok(c)) if v==c)
}
pub fn toggle() -> io::Result<bool> {
    let c = cmd()?;
    let old = value()?;
    if old.as_ref().is_some_and(|v| v != &c) {
        return Err(io::Error::other("同名启动项指向其他文件，未覆盖"));
    }
    let enable = old.is_none();
    let code = unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                VALUE,
                REG_SZ,
                c.as_ptr().cast(),
                (c.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, VALUE)
        }
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    Ok(enable)
}
pub fn icon(size: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            101 as PCWSTR,
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    }
}
pub fn notify(h: HWND, add: bool) -> bool {
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: icon(GetSystemMetrics(SM_CXSMICON)),
            ..Default::default()
        };
        for (c, v) in data
            .szTip
            .iter_mut()
            .zip("Pulse Panel  ·  点击打开，右键查看菜单".encode_utf16())
        {
            *c = v
        }
        if add {
            Shell_NotifyIconW(NIM_ADD, &data) != 0 || Shell_NotifyIconW(NIM_MODIFY, &data) != 0
        } else {
            Shell_NotifyIconW(NIM_DELETE, &data) != 0
        }
    }
}
pub fn menu(h: HWND, connected: bool, startup: bool) -> i32 {
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            return 0;
        }
        AppendMenuW(m, MF_STRING, 1, w!("打开设置"));
        AppendMenuW(
            m,
            MF_STRING,
            2,
            if connected {
                w!("断开机箱屏")
            } else {
                w!("连接机箱屏")
            },
        );
        AppendMenuW(
            m,
            if startup { MF_CHECKED } else { MF_STRING },
            3,
            w!("开机启动并连接"),
        );
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, 4, w!("退出 Pulse Panel"));
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(h);
        let choice = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            h,
            std::ptr::null(),
        );
        DestroyMenu(m);
        PostMessageW(h, WM_NULL, 0, 0);
        choice
    }
}
#[cfg(test)]
#[test]
fn quoting() {
    let s = String::from_utf16(&cmd().unwrap()).unwrap();
    assert!(s.starts_with('"') && s.ends_with("\" --tray\0"));
}

fn sensor_path() -> io::Result<std::path::PathBuf> {
    let path = std::env::current_exe()?.with_file_name("PulsePanel.Sensor.exe");
    if std::fs::read(&path)?
        != include_bytes!(concat!(env!("OUT_DIR"), "/PulsePanel.Sensor.exe")).as_slice()
    {
        return Err(io::Error::other("请使用与主程序同版本的温度组件"));
    }
    Ok(path)
}
pub fn start_sensor(h: HWND) -> io::Result<()> {
    launch_helper(h, sensor_path()?, std::process::id().to_string())
}

// The elevated FPS helper can start the matching temperature component
// under its own token. Both components follow the lifetime of the UI.
pub fn spawn_sensor(parent: u32) -> io::Result<()> {
    std::process::Command::new(sensor_path()?)
        .arg(parent.to_string())
        .spawn()?;
    Ok(())
}

pub fn start_fps(h: HWND, with_temperature: bool) -> io::Result<()> {
    let mode = if with_temperature {
        "--monitors"
    } else {
        "--fps"
    };
    launch_helper(
        h,
        std::env::current_exe()?,
        format!("{mode} {}", std::process::id()),
    )
}

fn launch_helper(h: HWND, path: std::path::PathBuf, args: String) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let p: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let arg: Vec<u16> = args.encode_utf16().chain([0]).collect();
    let ret = unsafe {
        ShellExecuteW(
            h,
            w!("runas"),
            p.as_ptr(),
            arg.as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };
    if ret as usize <= 32 {
        return Err(io::Error::other("需要允许 Windows 管理员授权"));
    }
    Ok(())
}
