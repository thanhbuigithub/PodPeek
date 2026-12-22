//! The named pipe between the app and the service. It carries lines of text in both directions.

use std::time::Duration;

use windows::core::{w, Error, Owned, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// The number changes when old and new versions no longer understand each other.
pub const NAME: &str = r"\\.\pipe\PodPeek.ListeningModes.1";
/// Longer than any line that makes sense.
const LONGEST_LINE: usize = 1024;

pub struct Pipe {
    handle: Owned<HANDLE>,
    /// Set by `close`, and stays set: a read that starts after it must end too.
    closing: Owned<HANDLE>,
}

// One thread reads while another writes. Windows allows that on an overlapped handle.
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}

impl Pipe {
    /// Waits for the app to connect. Only the user at this computer can.
    pub fn accept(name: &str) -> Result<Pipe> {
        let pipe = unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            // Full access for the system and administrators; read and write for whoever is signed in here.
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)"),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(
                &HSTRING::from(name),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                Some(&security),
            );
            let made = if handle.is_invalid() { Err(Error::from_thread()) } else { Ok(()) };
            LocalFree(Some(HLOCAL(descriptor.0)));
            made?;
            Pipe::new(handle)?
        };
        pipe.finish(|handle, overlapped| unsafe { ConnectNamedPipe(handle, Some(overlapped)) })?;
        Ok(pipe)
    }

    /// Waits up to `patience` for the service while it is starting or busy with another app.
    pub fn connect(name: &str, patience: Duration) -> Result<Pipe> {
        let name = HSTRING::from(name);
        let deadline = std::time::Instant::now() + patience;
        loop {
            let opened = unsafe {
                CreateFileW(
                    &name,
                    (GENERIC_READ | GENERIC_WRITE).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    // The other end may see who we are, but not act as us.
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    None,
                )
            };
            match opened {
                Ok(handle) => return unsafe { Pipe::new(handle) },
                Err(error) if std::time::Instant::now() >= deadline => return Err(error),
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }

    unsafe fn new(handle: HANDLE) -> Result<Pipe> {
        Ok(Pipe { handle: Owned::new(handle), closing: Owned::new(CreateEventW(None, true, false, PCWSTR::null())?) })
    }

    pub fn write_line(&self, line: &str) -> Result<()> {
        let bytes = format!("{line}\n");
        self.finish(|handle, overlapped| unsafe { WriteFile(handle, Some(bytes.as_bytes()), None, Some(overlapped)) })?;
        Ok(())
    }

    /// Calls `on_line` for every line, until the other end closes or `close` is called.
    pub fn read_lines(&self, mut on_line: impl FnMut(&str)) {
        let mut held = Vec::new();
        let mut buffer = [0u8; 256];
        loop {
            let read = self
                .finish(|handle, overlapped| unsafe { ReadFile(handle, Some(&mut buffer), None, Some(overlapped)) });
            let Ok(count @ 1..) = read else { return };
            held.extend_from_slice(&buffer[..count]);
            while let Some(end) = held.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = held.drain(..=end).collect();
                on_line(String::from_utf8_lossy(&line).trim_end());
            }
            if held.len() > LONGEST_LINE {
                return;
            }
        }
    }

    /// Makes `read_lines` return.
    pub fn close(&self) {
        let _ = unsafe { SetEvent(*self.closing) };
    }

    /// Starts an operation and waits until it is done. Returns the number of bytes.
    fn finish(&self, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Result<()>) -> Result<usize> {
        unsafe {
            let event = Owned::new(CreateEventW(None, true, false, PCWSTR::null())?);
            let mut overlapped = OVERLAPPED { hEvent: *event, ..Default::default() };
            match start(*self.handle, &mut overlapped) {
                Ok(()) => {}
                Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
                Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(0),
                Err(error) => return Err(error),
            }
            let mut count = 0;
            if WaitForMultipleObjects(&[*event, *self.closing], false, INFINITE) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(*self.handle, Some(&overlapped));
            }
            // Until this returns, Windows may still write to `overlapped` and to the buffer.
            GetOverlappedResult(*self.handle, &overlapped, &mut count, true)?;
            Ok(count as usize)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn lines_go_both_ways_until_one_end_closes() {
        let name = format!(r"\\.\pipe\PodPeek.Test.{}", std::process::id());
        let service = {
            let name = name.clone();
            thread::spawn(move || {
                let pipe = Pipe::accept(&name).unwrap();
                let mut heard = Vec::new();
                pipe.read_lines(|line| {
                    heard.push(line.to_owned());
                    pipe.write_line(&format!("got {line}")).unwrap();
                });
                heard
            })
        };
        let app = Arc::new(Pipe::connect(&name, Duration::from_secs(5)).unwrap());
        let reader = {
            let app = app.clone();
            thread::spawn(move || {
                let mut heard = Vec::new();
                app.read_lines(|line| {
                    heard.push(line.to_owned());
                    if heard.len() == 2 {
                        // Between two reads, when there is nothing to cancel yet.
                        app.close();
                    }
                });
                heard
            })
        };
        // The reader is already waiting, and writing works all the same.
        thread::sleep(Duration::from_millis(50));
        app.write_line("one").unwrap();
        app.write_line("two").unwrap();
        assert_eq!(reader.join().unwrap(), ["got one", "got two"]);
        drop(app);
        assert_eq!(service.join().unwrap(), ["one", "two"]);
    }
}
