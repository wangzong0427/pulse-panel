use super::stats::Frames;
use std::{io, ptr::null, sync::Mutex};
use windows_sys::{Win32::System::Diagnostics::Etw::*, core::GUID};

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const D3D9: GUID = GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9);

#[derive(Default)]
pub(super) struct Consumer {
    pub frames: Mutex<Frames>,
}
unsafe extern "system" fn record(ptr: *mut EVENT_RECORD) {
    let e = unsafe { &*ptr };
    let h = &e.EventHeader;
    let dxgi = h.ProviderId.data1 == DXGI.data1;
    if !(dxgi && matches!(h.EventDescriptor.Id, 42 | 55)
        || h.ProviderId.data1 == D3D9.data1 && h.EventDescriptor.Id == 1)
    {
        return;
    }
    let ctx = unsafe { &*e.UserContext.cast::<Consumer>() };
    let Ok(mut frames) = ctx.frames.lock() else {
        return;
    };
    if frames.pid == 0 || frames.pid != h.ProcessId {
        return;
    }
    // Present_Start payload begins with the swap chain pointer and flags.
    let width = if h.Flags as u32 & EVENT_HEADER_FLAG_32_BIT_HEADER != 0 {
        4
    } else {
        8
    };
    if e.UserData.is_null() || (e.UserDataLength as usize) < width + 4 {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(e.UserData.cast::<u8>(), width + 4) };
    if dxgi && data[width] & 1 != 0 {
        return;
    } // DXGI_PRESENT_TEST
    let mut id = [0; 8];
    id[..width].copy_from_slice(&data[..width]);
    // ProcessTrace converts QPC to FILETIME in 100 ns units.
    frames.push(u64::from_le_bytes(id), h.TimeStamp / 10);
}

#[repr(C)]
struct Properties {
    info: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}
pub(super) struct Trace {
    props: Properties,
    session: CONTROLTRACE_HANDLE,
    reader: PROCESSTRACE_HANDLE,
}
fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
impl Trace {
    pub fn start(ctx: &Consumer) -> io::Result<Self> {
        let mut name: Vec<_> = format!("PulsePanel-FPS-{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let mut props = Properties {
            info: Default::default(),
            name: [0; 128],
        };
        let p = &mut props.info;
        p.Wnode.BufferSize = size_of::<Properties>() as u32;
        p.Wnode.ClientContext = 1;
        p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        p.FlushTimer = 1;
        p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        let mut session = CONTROLTRACE_HANDLE::default();
        unsafe {
            check(StartTraceW(&mut session, name.as_ptr(), p))?;
            let mut trace = Self {
                props,
                session,
                reader: PROCESSTRACE_HANDLE { Value: u64::MAX },
            };
            let mut log = EVENT_TRACE_LOGFILEW {
                LoggerName: name.as_mut_ptr(),
                Context: std::ptr::from_ref(ctx).cast_mut().cast(),
                ..Default::default()
            };
            log.Anonymous1.ProcessTraceMode =
                PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(record);
            trace.reader = OpenTraceW(&mut log);
            if trace.reader.Value == u64::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(trace)
        }
    }
    pub fn capture(&self, pid: u32) -> io::Result<()> {
        // ETW copies the filter during EnableTraceEx2. Reapply it even when
        // switching directly between two games. The callback still rejects
        // events queued before the switch.
        let mut filter = EVENT_FILTER_DESCRIPTOR {
            Ptr: std::ptr::from_ref(&pid) as u64,
            Size: size_of::<u32>() as u32,
            Type: EVENT_FILTER_TYPE_PID,
        };
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut filter,
            FilterDescCount: 1,
            ..Default::default()
        };
        let (action, parameters) = if pid != 0 {
            (
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                std::ptr::from_ref(&params),
            )
        } else {
            (EVENT_CONTROL_CODE_DISABLE_PROVIDER, null())
        };
        for provider in [DXGI, D3D9] {
            // Both providers publish Present events under keyword Events (2).
            check(unsafe {
                EnableTraceEx2(self.session, &provider, action, 5, 2, 0, 0, parameters)
            })?;
        }
        Ok(())
    }
    pub fn reader(&self) -> PROCESSTRACE_HANDLE {
        self.reader
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        unsafe {
            ControlTraceW(
                self.session,
                null(),
                &mut self.props.info,
                EVENT_TRACE_CONTROL_STOP,
            );
            if self.reader.Value != u64::MAX {
                CloseTrace(self.reader);
            }
        }
    }
}
pub(super) fn consume(reader: PROCESSTRACE_HANDLE) {
    unsafe {
        ProcessTrace(&reader, 1, null(), null());
    }
}
