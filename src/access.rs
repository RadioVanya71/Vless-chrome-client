//! Browser gateways are accessible only to authorized Windows executables.
//! No extension access to requests or cookies is needed.
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;

#[derive(Clone, Default)]
pub(crate) struct Access {
    #[cfg(windows)]
    paths: Arc<Vec<PathBuf>>,
}

impl Access {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        #[cfg(not(windows))]
        let _ = paths;
        Self {
            #[cfg(windows)]
            paths: Arc::new(
                paths
                    .into_iter()
                    .filter_map(|path| path.canonicalize().ok())
                    .collect(),
            ),
        }
    }

    pub async fn permits(&self, stream: &tokio::net::TcpStream) -> bool {
        #[cfg(not(windows))]
        {
            stream.peer_addr().is_ok_and(|addr| addr.ip().is_loopback())
        }
        #[cfg(windows)]
        {
            let (Ok(peer), Ok(local)) = (stream.peer_addr(), stream.local_addr()) else {
                return false;
            };
            let paths = self.paths.clone();
            tokio::task::spawn_blocking(move || {
                windows::authorized(peer.port(), local.port(), &paths)
            })
            .await
            .unwrap_or(false)
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{ffi::OsString, net::Ipv4Addr, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
        },
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    };

    // Match the exact client end of the accepted TCP connection, never a
    // listening socket or a process chosen by name. Windows stores ports in
    // network byte order. Buffer starts with DWORD count, followed by rows.
    fn owner(peer: u16, local: u16) -> Option<u32> {
        let ip = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
        let mut size = 16384u32;
        for _ in 0..4 {
            if size > 16 * 1024 * 1024 {
                return None;
            }
            let mut words = vec![0u32; (size as usize).div_ceil(4)];
            // SAFETY: DWORD-aligned, writable storage sized for size bytes.
            let rc = unsafe {
                GetExtendedTcpTable(
                    words.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    2,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
            if rc == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if rc != 0 {
                return None;
            }
            let count = *words.first()? as usize;
            if count > (words.len() - 1) / (std::mem::size_of::<MIB_TCPROW_OWNER_PID>() / 4) {
                return None;
            }
            // SAFETY: MIB_TCPROW_OWNER_PID is a C structure of DWORDs and the
            // complete array is within the live buffer as checked above.
            let rows = unsafe {
                std::slice::from_raw_parts(
                    words[1..].as_ptr().cast::<MIB_TCPROW_OWNER_PID>(),
                    count,
                )
            };
            return rows
                .iter()
                .find(|r| {
                    r.dwState == 5
                        && r.dwLocalAddr == ip
                        && r.dwRemoteAddr == ip
                        && r.dwLocalPort == u32::from(peer.to_be())
                        && r.dwRemotePort == u32::from(local.to_be())
                })
                .map(|r| r.dwOwningPid);
        }
        None
    }

    fn session(pid: u32) -> Option<u32> {
        let mut id = 0;
        // SAFETY: valid DWORD output pointer.
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
    }

    fn image(pid: u32) -> Option<PathBuf> {
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        // SAFETY: query-only handle, closed on both query outcomes, buffer
        // capacity is expressed in UTF-16 code units.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 {
                return None;
            }
        }
        PathBuf::from(OsString::from_wide(&buf[..len as usize]))
            .canonicalize()
            .ok()
    }

    pub fn authorized(peer: u16, local: u16, paths: &[PathBuf]) -> bool {
        let Some(pid) = owner(peer, local) else {
            return false;
        };
        let me = std::process::id();
        if pid == me {
            return true;
        } // browser route self-test
        let Some(id) = session(me) else {
            return false;
        };
        session(pid) == Some(id) && image(pid).is_some_and(|path| paths.contains(&path))
    }
}
