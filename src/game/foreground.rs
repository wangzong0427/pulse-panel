use windows_sys::Win32::{
    Foundation::*, Graphics::Gdi::*, System::Threading::*, UI::WindowsAndMessaging::*,
};

fn candidate(path: &str, class: &str, fullscreen: bool) -> bool {
    let exe = path.rsplit('\\').next().unwrap_or("");
    if matches!(
        exe,
        "explorer.exe"
            | "dwm.exe"
            | "chrome.exe"
            | "firefox.exe"
            | "msedge.exe"
            | "brave.exe"
            | "opera.exe"
            | "vlc.exe"
            | "mpv.exe"
            | "potplayermini64.exe"
            | "steam.exe"
            | "steamwebhelper.exe"
            | "discord.exe"
            | "epicgameslauncher.exe"
            | "applicationframehost.exe"
            | "obs64.exe"
            | "code.exe"
    ) || class.starts_with("Chrome_WidgetWin")
    {
        return false;
    }
    fullscreen
        || matches!(
            class,
            "UnityWndClass"
                | "UnrealWindow"
                | "Valve001"
                | "GLFW30"
                | "SDL_app"
                | "SDL2_app"
                | "SDL3_app"
        )
        || [
            r"\steamapps\common\",
            r"\epic games\",
            r"\xboxgames\",
            r"\riot games\",
            r"\gog galaxy\games\",
            r"\games\",
        ]
        .iter()
        .any(|part| path.contains(part))
}
pub(super) fn target() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid == std::process::id()
        {
            return 0;
        }
        let mut class = [0; 256];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), 256);
        let class = String::from_utf16_lossy(&class[..n as usize]);
        let mut path = [0; 1024];
        let mut len = path.len() as u32;
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return 0;
        }
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return 0;
        }
        let path = String::from_utf16_lossy(&path[..len as usize]).to_ascii_lowercase();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut r = RECT::default();
        let full = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
            != 0
            && GetWindowRect(hwnd, &mut r) != 0
            && r.left <= info.rcMonitor.left
            && r.right >= info.rcMonitor.right
            && r.top <= info.rcMonitor.top
            && r.bottom >= info.rcMonitor.bottom
            && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == 0;
        if candidate(&path, &class, full) {
            pid
        } else {
            0
        }
    }
}
#[test]
fn filters_desktop_and_recognizes_games() {
    assert!(!candidate(r"c:\chrome.exe", "", true));
    assert!(!candidate("editor.exe", "", false));
    assert!(candidate(r"d:\steamapps\common\test\test.exe", "", false));
    assert!(candidate("game.exe", "UnityWndClass", false));
    assert!(candidate("game.exe", "", true));
}
