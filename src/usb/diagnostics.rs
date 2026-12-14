//! Read Windows' device history only when libusb cannot see the video interface.
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Foundation::DEVPROPKEY,
    },
    core::w,
};

const MISSING: &str = "未找到 VK03 视频接口，请检查 USB 连接和驱动";
const INVALID: &str = "机箱屏原 USB 端口描述符无效（代码 43），请关机并完全断电后再试";
const NO_VIDEO: &str = "Windows 已识别 VK03，但未找到视频接口，请检查 MS USB Display 驱动";

fn property(node: u32, key: &DEVPROPKEY, expected: u32) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut size = size_of_val(&buf) as u32;
    let mut kind = 0;
    let result = unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, buf.as_mut_ptr().cast(), &mut size, 0)
    };
    if result != CR_SUCCESS || kind != expected {
        return None;
    }
    let value = &buf[..buf.iter().position(|&c| c == 0)?];
    (!value.is_empty()).then(|| String::from_utf16_lossy(value).to_ascii_uppercase())
}

#[derive(PartialEq, Eq)]
struct Port {
    parent: String,
    location: String,
}

fn port(node: u32) -> Option<Port> {
    Some(Port {
        parent: property(node, &DEVPKEY_Device_Parent, DEVPROP_TYPE_STRING)?,
        location: property(node, &DEVPKEY_Device_LocationInfo, DEVPROP_TYPE_STRING)?,
    })
}

fn describe(previous: &[Port], failed: &[Port]) -> &'static str {
    if failed.iter().any(|p| previous.contains(p)) {
        INVALID
    } else {
        MISSING
    }
}

pub(super) fn missing_video() -> &'static str {
    // Include disconnected devices to correlate the old VK03 with a current
    // enumeration failure. Never attribute another hub's code 43 to this panel.
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR;
    let mut len = 0;
    let mut previous = Vec::new();
    let mut failed = Vec::new();
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, w!("USB"), flags) != CR_SUCCESS || len == 0 {
            return MISSING;
        }
        let mut ids = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(w!("USB"), ids.as_mut_ptr(), len, flags) != CR_SUCCESS {
            return MISSING;
        }
        for id in ids.split_inclusive(|&v| v == 0) {
            let Some(name) = id.strip_suffix(&[0]) else {
                continue;
            };
            let name = String::from_utf16_lossy(name).to_ascii_uppercase();
            let mut node = 0;
            if name.starts_with("USB\\VID_345F&PID_9132\\") {
                if CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL)
                    == CR_SUCCESS
                {
                    return NO_VIDEO;
                }
                if CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_PHANTOM)
                    == CR_SUCCESS
                {
                    previous.extend(port(node));
                }
            } else if name.starts_with("USB\\VID_0000&")
                && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL)
                    == CR_SUCCESS
            {
                let (mut status, mut problem) = (0, 0);
                if CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == CR_SUCCESS
                    && status & DN_HAS_PROBLEM != 0
                    && problem == CM_PROB_FAILED_POST_START
                    && property(node, &DEVPKEY_Device_HardwareIds, DEVPROP_TYPE_STRING_LIST)
                        .as_deref()
                        == Some(r"USB\DEVICE_DESCRIPTOR_VALIDATION_FAILURE")
                {
                    failed.extend(port(node));
                }
            }
        }
    }
    describe(&previous, &failed)
}

#[test]
fn requires_same_hub_and_port() {
    let at = |hub: &str, port: &str| Port {
        parent: hub.into(),
        location: port.into(),
    };
    let previous = [at("A", "1")];
    assert_eq!(describe(&previous, &[]), MISSING);
    assert_eq!(describe(&previous, &[at("B", "1"), at("A", "2")]), MISSING);
    assert_eq!(describe(&previous, &[at("A", "1")]), INVALID);
}

#[test]
#[ignore = "requires a VK03 port with an invalid USB device descriptor"]
fn diagnose_failed_port() {
    assert_eq!(missing_video(), INVALID);
    let (tx, rx) = std::sync::mpsc::channel();
    let (frames, input) = std::sync::mpsc::channel();
    drop(frames);
    super::start(input, tx, 0, &std::sync::atomic::AtomicBool::new(false));
    let super::Event::Failed(error) = rx.recv().unwrap() else {
        panic!("expected device discovery to fail");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(error.to_string(), INVALID);
}
