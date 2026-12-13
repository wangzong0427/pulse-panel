// Older QQMusic releases do not publish SMTC metadata. Never infer playback
// from a window or process alone, and never dispatch global media keys.
use super::{Command, Reading};
use std::ptr::null_mut;
use windows::{
    Win32::{
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::Interface,
};
use windows_sys::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

fn is_qq(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut n = path.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut n);
        CloseHandle(h);
        ok != 0
            && String::from_utf16_lossy(&path[..n as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("QQMusic.exe"))
    }
}
struct Window {
    pid: u32,
    handle: HWND,
    track: Option<(String, String)>,
}
fn split(title: &str) -> Option<(String, String)> {
    let s = title
        .trim()
        .trim_end_matches(" - QQ音乐")
        .trim_end_matches(" - QQMusic");
    let (song, artist) = s.rsplit_once(" - ")?;
    if song.is_empty()
        || artist.is_empty()
        || song.starts_with("QQ音乐")
        || song.starts_with("QQMusic")
    {
        return None;
    }
    Some((song.trim().into(), artist.trim().into()))
}
unsafe extern "system" fn find(h: HWND, l: LPARAM) -> i32 {
    unsafe {
        let w = &mut *(l as *mut Window);
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        if pid != w.pid {
            return 1;
        }
        let mut buf = [0; 512];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), 512);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if let Some(pair) = split(&title) {
            w.handle = h;
            w.track = Some(pair);
            return 0;
        }
        if title.contains("QQ音乐") || title.contains("QQMusic") {
            w.handle = h;
        }
        1
    }
}
pub fn read(command: Option<Command>) -> Option<Reading> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let endpoints = devices
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ok()?;
        let mut candidate = None;
        for i in 0..endpoints.GetCount().ok()? {
            let Ok(endpoint) = endpoints.Item(i) else {
                continue;
            };
            let Ok(manager) = endpoint.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            for j in 0..sessions.GetCount().unwrap_or_default() {
                let Ok(session) = sessions.GetSession(j) else {
                    continue;
                };
                let Ok(pid) = session
                    .cast::<IAudioSessionControl2>()
                    .and_then(|s| s.GetProcessId())
                else {
                    continue;
                };
                if pid == 0 || !is_qq(pid) {
                    continue;
                }
                let active = session.GetState().ok() == Some(AudioSessionStateActive)
                    && session
                        .cast::<IAudioMeterInformation>()
                        .and_then(|m| m.GetPeakValue())
                        .is_ok_and(|v| v > 0.00001);
                if active || candidate.is_none() {
                    candidate = Some((pid, active))
                }
            }
        }
        let (pid, playing) = candidate?;
        let mut w = Window {
            pid,
            handle: null_mut(),
            track: None,
        };
        EnumWindows(Some(find), &mut w as *mut Window as isize);
        if let Some(cmd) = command
            && !w.handle.is_null()
        {
            let code = match cmd {
                Command::Previous => 11,
                Command::Toggle => 14,
                Command::Next => 12,
            };
            PostMessageW(w.handle, WM_APPCOMMAND, w.handle as usize, code << 16);
        }
        let (title, artist) = w.track.unwrap_or_default();
        Some(Reading {
            title,
            artist,
            playing,
            ..Default::default()
        })
    }
}
#[test]
fn titles() {
    assert_eq!(
        split("潮汐来信 - 林屿 - QQ音乐"),
        Some(("潮汐来信".into(), "林屿".into()))
    );
    assert!(split("QQ音乐 - 听我想听").is_none());
}
