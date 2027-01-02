//! Console subsystem stdio MCP bridge forwarding JSON-RPC 2.0 lines to `ici.exe`
//! over the authenticated current-user Named Pipe (`\\.\pipe\ici-mcp-<sid_hash>-<sess>`).

#[cfg(windows)]
fn main() {
    use ici::mcp::{ERR_DISABLED, JsonValue, jsonrpc_error, pipe_name, read_frame, write_frame};
    use std::{
        io::{self, BufRead, Read, Write},
        ptr::{null, null_mut},
    };
    use windows_sys::{
        Win32::{
            Foundation::{
                CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
            },
            Security::{
                Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY,
                TOKEN_USER, TokenUser,
            },
            Storage::FileSystem::{
                CreateFileW, FILE_SHARE_NONE, FlushFileBuffers, OPEN_EXISTING, ReadFile, WriteFile,
            },
            System::{
                RemoteDesktop::ProcessIdToSessionId,
                Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcessToken},
            },
        },
        core::PWSTR,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    struct PipeClient(HANDLE);
    impl Drop for PipeClient {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    impl Read for PipeClient {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut n = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.0,
                    buf.as_mut_ptr(),
                    buf.len().min(u32::MAX as usize) as u32,
                    &mut n,
                    null_mut(),
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(n as usize)
            }
        }
    }
    impl Write for PipeClient {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut n = 0u32;
            let ok = unsafe {
                WriteFile(
                    self.0,
                    buf.as_ptr(),
                    buf.len().min(u32::MAX as usize) as u32,
                    &mut n,
                    null_mut(),
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(n as usize)
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            let _ = unsafe { FlushFileBuffers(self.0) };
            Ok(())
        }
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

    let Some(sid) = current_user_sid() else {
        eprintln!("ici-mcp: 현재 사용자 SID를 확인하지 못했습니다.");
        std::process::exit(1);
    };
    let mut sess = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut sess);
    }
    let path = wide(&pipe_name(&sid, sess));
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_notification = JsonValue::parse(trimmed)
            .ok()
            .is_some_and(|v| v.get("id").is_none());

        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_NONE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            if !is_notification {
                let id = JsonValue::parse(trimmed)
                    .ok()
                    .and_then(|v| v.get("id").cloned())
                    .unwrap_or(JsonValue::Null);
                let err = jsonrpc_error(
                    &id,
                    ERR_DISABLED,
                    "ici.exe가 실행 중이 아니거나 ici.ini에서 mcp_enabled = true가 꺼져 있습니다.",
                );
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
            }
            continue;
        }
        let mut client = PipeClient(handle);
        if write_frame(&mut client, trimmed.as_bytes()).is_err() {
            break;
        }
        if is_notification {
            continue;
        }
        if let Ok(resp) = read_frame(&mut client)
            && let Ok(text) = std::str::from_utf8(&resp)
        {
            let _ = writeln!(out, "{text}");
            let _ = out.flush();
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ici-mcp 브리지는 Windows 11 Named Pipe 전용입니다.");
    std::process::exit(2);
}
