//! Installs and removes the service. Both need administrator rights, and ask Windows for them when they are missing.
//!
//! The service runs as the system, so its program must not be a file that the user, or anything the user runs, can
//! replace. That is why it gets its own copy under Program Files.

use std::error::Error;
use std::fmt::{self, Display};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::core::{w, Owned, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_SERVICE_DOES_NOT_EXIST};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, IsUserAnAdmin, SHGetKnownFolderPath, ShellExecuteExW, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::service::{self, run_command};
use crate::home::{self, log};

pub const INSTALL: &str = "--modes-setup";
pub const REMOVE: &str = "--modes-remove";
pub const SERVICE: &str = "--modes-service";

/// The driver that provides the virtual USB port. This exact file was tried out, so no other is accepted.
const USBIP_SETUP: &str = "https://github.com/vadimgrn/usbip-win2/releases/download/v.0.9.8.1/USBip-0.9.8.1-x64.exe";
const USBIP_SETUP_SHA256: &str = "38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a";
const USBIP_SETUP_TIMEOUT: Duration = Duration::from_secs(300);

/// Stopping includes giving the adapter back.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Debug)]
pub enum SetupError {
    /// The user said no when Windows asked for administrator rights.
    Declined,
    Failed(String),
}

impl Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SetupError::Declined => f.write_str("administrator rights were declined"),
            SetupError::Failed(reason) => f.write_str(reason),
        }
    }
}

impl Error for SetupError {}

impl From<String> for SetupError {
    fn from(reason: String) -> Self {
        SetupError::Failed(reason)
    }
}

impl From<io::Error> for SetupError {
    fn from(error: io::Error) -> Self {
        SetupError::Failed(error.to_string())
    }
}

impl From<windows::core::Error> for SetupError {
    fn from(error: windows::core::Error) -> Self {
        SetupError::Failed(error.to_string())
    }
}

/// Where the service lives, with its log. Users can read it, only administrators can change it.
pub fn folder() -> PathBuf {
    program_files().join("PodPeek Listening Modes")
}

pub fn usbip_exe() -> PathBuf {
    program_files().join("USBip").join("usbip.exe")
}

pub fn is_installed() -> bool {
    service_exe().exists()
}

/// Whether the service is the same version as this program.
pub fn is_current() -> bool {
    let same = || Some(fs::read(service_exe()).ok()? == fs::read(std::env::current_exe().ok()?).ok()?);
    usbip_exe().exists() && same().unwrap_or(false)
}

/// Installs the service, or brings it up to date. Takes a few seconds, and longer when the driver has to be downloaded.
pub fn install() -> Result<(), SetupError> {
    if !is_elevated() {
        return elevate(INSTALL);
    }
    home::use_folder(folder());
    if !usbip_exe().exists() {
        install_usbip()?;
    }
    let manager = unsafe { Owned::new(OpenSCManagerW(None, None, SC_MANAGER_ALL_ACCESS)?) };
    let service = match open(*manager)? {
        Some(service) => {
            stop(*service)?;
            service
        }
        None => create(*manager)?,
    };
    // Windows can keep the program of a stopped service open for a moment.
    patiently(|| fs::copy(std::env::current_exe()?, service_exe()))?;
    configure(*service)?;
    unsafe { StartServiceW(*service, None) }?;
    wait_for(*service, SERVICE_RUNNING)?;
    log("Listening modes installed");
    Ok(())
}

/// Stops the service, which gives the adapter back, and removes it. The usbip-win2 driver stays: it has its own entry
/// in Windows' list of apps, and another program may use it.
pub fn remove() -> Result<(), SetupError> {
    if !is_elevated() {
        return elevate(REMOVE);
    }
    home::use_folder(folder());
    let manager = unsafe { Owned::new(OpenSCManagerW(None, None, SC_MANAGER_ALL_ACCESS)?) };
    if let Some(service) = open(*manager)? {
        stop(*service)?;
        // Without the service and its note, nothing would ever bring Bluetooth back.
        if !service::give_back() {
            return Err("the Bluetooth adapter could not go back to its own driver".to_owned().into());
        }
        unsafe { DeleteService(*service) }?;
    }
    home::close_log();
    patiently(|| fs::remove_dir_all(folder()))?;
    Ok(())
}

/// Under another name than the app, so that ending every PodPeek.exe, as the installer does, spares the service.
fn service_exe() -> PathBuf {
    folder().join("PodPeekModes.exe")
}

/// Asked from Windows: an environment variable could point an elevated program somewhere else.
fn program_files() -> PathBuf {
    unsafe {
        let Ok(path) = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) else {
            return PathBuf::from(r"C:\Program Files");
        };
        let folder = PathBuf::from(String::from_utf16_lossy(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        folder
    }
}

fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

/// Runs this program again with administrator rights, and waits for it.
fn elevate(argument: &str) -> Result<(), SetupError> {
    let (exe, argument) = (HSTRING::from(std::env::current_exe()?.as_path()), HSTRING::from(argument));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let mut code = 0;
    unsafe {
        ShellExecuteExW(&mut info).map_err(|error| match error.code() {
            code if code == ERROR_CANCELLED.to_hresult() => SetupError::Declined,
            _ => error.into(),
        })?;
        let process = Owned::new(info.hProcess);
        WaitForSingleObject(*process, INFINITE);
        GetExitCodeProcess(*process, &mut code)?;
    }
    match code {
        0 => Ok(()),
        _ => Err(format!("{argument} failed, see {}", folder().join("log.txt").display()).into()),
    }
}

fn install_usbip() -> Result<(), SetupError> {
    // In the service's folder, where nobody can swap the file between the check and the start.
    let file = folder().join("usbip-setup.exe");
    download_usbip(&file)?;
    log("Installing the usbip-win2 driver");
    let result =
        run_command(&file, &["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/TYPE=compact"], USBIP_SETUP_TIMEOUT);
    let _ = fs::remove_file(&file);
    result?;
    if !usbip_exe().exists() {
        return Err("the usbip-win2 setup did not install usbip.exe".to_owned().into());
    }
    Ok(())
}

fn download_usbip(file: &Path) -> Result<(), SetupError> {
    let target = HSTRING::from(file);
    unsafe { URLDownloadToFileW(None, &HSTRING::from(USBIP_SETUP), &target, 0, None) }
        .map_err(|error| format!("could not download {USBIP_SETUP}: {error}"))?;
    if sha256(&fs::read(file)?) != USBIP_SETUP_SHA256 {
        let _ = fs::remove_file(file);
        return Err("the downloaded usbip-win2 setup is not the expected file".to_owned().into());
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    let mut digest = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    // Without a digest nothing matches.
    if status.is_err() {
        return String::new();
    }
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn open(manager: SC_HANDLE) -> Result<Option<Owned<SC_HANDLE>>, SetupError> {
    match unsafe { OpenServiceW(manager, &HSTRING::from(service::NAME), SERVICE_ALL_ACCESS) } {
        Ok(service) => Ok(Some(unsafe { Owned::new(service) })),
        Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn create(manager: SC_HANDLE) -> Result<Owned<SC_HANDLE>, SetupError> {
    let command = format!("\"{}\" {SERVICE}", service_exe().display());
    let service = unsafe {
        CreateServiceW(
            manager,
            &HSTRING::from(service::NAME),
            w!("PodPeek Listening Modes"),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            // Not on demand: after a power cut the adapter has to be restored even if nobody opens the app.
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            &HSTRING::from(command),
            None,
            None,
            None,
            None,
            None,
        )?
    };
    Ok(unsafe { Owned::new(service) })
}

fn configure(service: SC_HANDLE) -> Result<(), SetupError> {
    let mut text: Vec<u16> =
        "Lets PodPeek change the listening mode of AirPods. Uses the Bluetooth adapter only while PodPeek asks for it."
            .encode_utf16()
            .chain([0])
            .collect();
    let description = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
    // After a crash the adapter waits for the service to come back.
    let mut restart = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 1000 }; 3];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 3600,
        cActions: restart.len() as u32,
        lpsaActions: restart.as_mut_ptr(),
        ..Default::default()
    };
    let shutdown = SERVICE_PRESHUTDOWN_INFO { dwPreshutdownTimeout: SERVICE_TIMEOUT.as_millis() as u32 };
    unsafe {
        ChangeServiceConfig2W(service, SERVICE_CONFIG_DESCRIPTION, Some((&raw const description).cast()))?;
        ChangeServiceConfig2W(service, SERVICE_CONFIG_FAILURE_ACTIONS, Some((&raw const failure).cast()))?;
        ChangeServiceConfig2W(service, SERVICE_CONFIG_PRESHUTDOWN_INFO, Some((&raw const shutdown).cast()))?;
    }
    Ok(())
}

fn stop(service: SC_HANDLE) -> Result<(), SetupError> {
    // Fails when it is not running, which is just as good.
    let _ = unsafe { ControlService(service, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default()) };
    wait_for(service, SERVICE_STOPPED)
}

fn wait_for(service: SC_HANDLE, state: SERVICE_STATUS_CURRENT_STATE) -> Result<(), SetupError> {
    let deadline = Instant::now() + SERVICE_TIMEOUT;
    let mut status = SERVICE_STATUS::default();
    loop {
        unsafe { QueryServiceStatus(service, &mut status) }?;
        if status.dwCurrentState == state {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("the service is in state {:?}, not {state:?}", status.dwCurrentState).into());
        }
        sleep(Duration::from_millis(100));
    }
}

fn patiently<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match attempt() {
            Err(_) if Instant::now() < deadline => sleep(Duration::from_millis(200)),
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_the_published_kind_of_hash() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    #[ignore = "downloads 25 MB"]
    fn the_driver_download_is_the_expected_file() {
        let file = std::env::temp_dir().join(format!("podpeek-usbip-{}.exe", std::process::id()));
        download_usbip(&file).unwrap();
        fs::remove_file(file).unwrap();
    }
}
