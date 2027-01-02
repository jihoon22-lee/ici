//! Authenticated Windows Named Pipe MCP server (`ici-ipc` background thread).
//!
//! Security hardening:
//! - Disabled by default (`config.is_mcp_enabled() == false` -> zero pipe listeners).
//! - Pipe name scoped by hashed current-user SID and session ID.
//! - `FILE_FLAG_FIRST_PIPE_INSTANCE` blocks pipe squatting/hijacking.
//! - `PIPE_REJECT_REMOTE_CLIENTS` blocks all remote network clients.
//! - Explicit SDDL DACL `D:(A;;GA;;;<USER_SID>)` restricts access to the current user SID.
//! - Resolves caller process PID and executable basename for interactive banner display.

use super::wide;
use ici::mcp::{
    PointRequest, PublishedSlot, RouteOutcome, cancelled_response, pipe_name, read_frame,
    route_request, write_frame,
};
use std::{
    io::{self, Read, Write},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Instant,
};
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE,
            LocalFree,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, FlushFileBuffers,
            GENERIC_READ, GENERIC_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        },
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::PWSTR,
};

pub(super) const WM_APP_MCP: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 12;

pub struct PendingPoint {
    pub req: PointRequest,
    reply: mpsc::Sender<String>,
}

impl PendingPoint {
    pub fn reply(self, json: String) {
        let _ = self.reply.send(json);
    }

    pub fn cancel(self) {
        let _ = self.reply.send(cancelled_response(&self.req.id));
    }
}

pub struct McpServer {
    pipe: String,
    stop: Arc<AtomicBool>,
    pub slot: Arc<Mutex<PublishedSlot>>,
    inbox: mpsc::Receiver<PendingPoint>,
    point_busy: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl McpServer {
    pub fn start(notify_hwnd: HWND) -> Result<Self, String> {
        let sid = current_user_sid().ok_or("현재 사용자 SID를 읽지 못했습니다.")?;
        let session_id = current_session_id();
        let pipe = pipe_name(&sid, session_id);
        let stop = Arc::new(AtomicBool::new(false));
        let slot = Arc::new(Mutex::new(PublishedSlot::default()));
        let point_busy = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let hwnd_raw = notify_hwnd as isize;
        let stop_c = stop.clone();
        let slot_c = slot.clone();
        let busy_c = point_busy.clone();
        let pipe_c = pipe.clone();
        let sid_c = sid;

        let worker = std::thread::Builder::new()
            .name("ici-ipc".into())
            .spawn(move || {
                serve_loop(&pipe_c, &sid_c, hwnd_raw, stop_c, slot_c, busy_c, tx);
            })
            .map_err(|e| format!("MCP 파이프 스레드를 시작하지 못했습니다: {e}"))?;

        Ok(Self {
            pipe,
            stop,
            slot,
            inbox: rx,
            point_busy,
            worker: Some(worker),
        })
    }

    pub fn publish_context(&self, context_json: String) {
        if let Ok(mut guard) = self.slot.lock() {
            guard.publish(context_json, Instant::now());
        }
    }

    pub fn try_take_point_request(&self) -> Option<PendingPoint> {
        self.inbox.try_recv().ok()
    }

    #[allow(dead_code)]
    pub fn clear_busy(&self) {
        self.point_busy.store(false, Ordering::Release);
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.slot.lock() {
            guard.clear();
        }
        // Wake ConnectNamedPipe briefly so shutdown never blocks.
        let wide_name = wide(&self.pipe);
        unsafe {
            let h = CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_NONE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if h != INVALID_HANDLE_VALUE {
                CloseHandle(h);
            }
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct PipeIo(HANDLE);
impl Read for PipeIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut read = 0u32;
        let ok = unsafe {
            ReadFile(
                self.0,
                buf.as_mut_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                &mut read,
                null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(read as usize)
        }
    }
}
impl Write for PipeIo {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.0,
                buf.as_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                &mut written,
                null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(written as usize)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        let _ = unsafe { FlushFileBuffers(self.0) };
        Ok(())
    }
}

fn current_session_id() -> u32 {
    let mut sid = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut sid);
    }
    sid
}

fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, null_mut(), 0, &mut needed);
        if needed == 0 || needed > 4096 {
            CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut str_sid: PWSTR = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut str_sid) == 0 || str_sid.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *str_sid.add(len) != 0 {
            len += 1;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(str_sid, len));
        LocalFree(str_sid.cast());
        Some(out)
    }
}

fn client_identity(pipe: HANDLE) -> (u32, String) {
    unsafe {
        let mut pid = 0u32;
        if GetNamedPipeClientProcessId(pipe, &mut pid) == 0 || pid == 0 {
            return (0, "MCP 클라이언트".into());
        }
        let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc_h.is_null() {
            return (pid, format!("PID {pid}"));
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(proc_h);
        if ok == 0 || len == 0 {
            return (pid, format!("PID {pid}"));
        }
        let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        let base = std::path::Path::new(&full)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("MCP 클라이언트");
        (pid, base.to_string())
    }
}

fn serve_loop(
    pipe_path: &str,
    user_sid: &str,
    notify_hwnd: isize,
    stop: Arc<AtomicBool>,
    slot: Arc<Mutex<PublishedSlot>>,
    point_busy: Arc<AtomicBool>,
    tx: mpsc::Sender<PendingPoint>,
) {
    let sddl = wide(&format!("D:(A;;GA;;;{user_sid})"));
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return;
    }
    struct SdGuard(PSECURITY_DESCRIPTOR);
    impl Drop for SdGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0.cast());
                }
            }
        }
    }
    let _sd_guard = SdGuard(sd);

    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let name_w = wide(pipe_path);
    let pipe = unsafe {
        CreateNamedPipeW(
            name_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            &sa,
        )
    };
    if pipe == INVALID_HANDLE_VALUE {
        return;
    }
    struct PipeGuard(HANDLE);
    impl Drop for PipeGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    let _pipe_guard = PipeGuard(pipe);

    while !stop.load(Ordering::Acquire) {
        let connected = unsafe {
            ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
        };
        if !connected || stop.load(Ordering::Acquire) {
            unsafe {
                DisconnectNamedPipe(pipe);
            }
            continue;
        }
        let (pid, name) = client_identity(pipe);
        let mut io = PipeIo(pipe);
        while !stop.load(Ordering::Acquire) {
            let Ok(frame) = read_frame(&mut io) else {
                break;
            };
            let Ok(raw_json) = std::str::from_utf8(&frame) else {
                break;
            };
            let outcome = {
                let Ok(mut guard) = slot.lock() else {
                    break;
                };
                route_request(
                    raw_json,
                    &mut guard,
                    point_busy.load(Ordering::Acquire),
                    &name,
                    pid,
                    Instant::now(),
                )
            };
            match outcome {
                RouteOutcome::NoResponse => {}
                RouteOutcome::Response(resp) => {
                    if write_frame(&mut io, resp.as_bytes()).is_err() {
                        break;
                    }
                }
                RouteOutcome::RequestPoint(req) => {
                    point_busy.store(true, Ordering::Release);
                    let req_id = req.id.clone();
                    let (rtx, rrx) = mpsc::channel();
                    if tx.send(PendingPoint { req, reply: rtx }).is_err() {
                        point_busy.store(false, Ordering::Release);
                        let _ = write_frame(&mut io, cancelled_response(&req_id).as_bytes());
                        break;
                    }
                    unsafe {
                        PostMessageW(notify_hwnd as HWND, WM_APP_MCP, 0, 0);
                    }
                    let reply = rrx
                        .recv_timeout(ici::mcp::REQUEST_POINT_TIMEOUT)
                        .unwrap_or_else(|_| cancelled_response(&req_id));
                    point_busy.store(false, Ordering::Release);
                    if write_frame(&mut io, reply.as_bytes()).is_err() {
                        break;
                    }
                }
            }
        }
        unsafe {
            DisconnectNamedPipe(pipe);
        }
    }
}
