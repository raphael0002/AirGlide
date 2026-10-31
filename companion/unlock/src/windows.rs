//! Win32 side of the Remote Unlock service: the service entry point, the two named pipes with
//! their access lists, reading the caller's account from its token, the TPM through the
//! Platform Crypto Provider, checking a password with `LogonUserW`, the Group Policy check, and
//! the enrollment file under `%ProgramData%`.
//!
//! This is the only module of the crate with `unsafe`: every Win32 call crosses the FFI
//! boundary. Each block says why it is sound.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use airmouse_companion::unlock_ipc::{
    Credential, Failure, PROVIDER_PIPE, Request, Response, SERVICE_PIPE, Status, read_frame,
    write_frame,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_CALL_NOT_IMPLEMENTED, ERROR_PIPE_CONNECTED,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, NO_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_OAEP_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_SHA256_ALGORITHM,
    MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_FLAGS, NCRYPT_KEY_HANDLE, NCRYPT_MACHINE_KEY_FLAG,
    NCRYPT_PAD_OAEP_FLAG, NCRYPT_PROV_HANDLE, NCryptCreatePersistedKey, NCryptDecrypt,
    NCryptEncrypt, NCryptFinalizeKey, NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT,
    LogonUserW, LookupAccountSidW, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    RevertToSelf, SECURITY_ATTRIBUTES, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_FIRST_PIPE_INSTANCE,
    PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::IO::CancelSynchronousIo;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientSessionId, ImpersonateNamedPipeClient,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::RemoteDesktop::WTSSESSION_NOTIFICATION;
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE, SERVICE_CONTROL_SHUTDOWN,
    SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW,
    SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};
use windows_sys::Win32::UI::WindowsAndMessaging::{WTS_SESSION_LOGON, WTS_SESSION_UNLOCK};
use zeroize::Zeroizing;

use crate::vault::{Caller, Delivery, Host, Tpm, Vault, decode_record, encode_record};

/// The service name `sc.exe` registers.
pub const SERVICE_NAME: &str = "AirGlideUnlock";
/// The AirGlide credential provider's CLSID (`companion/unlock/provider`).
pub const PROVIDER_CLSID: &str = "{DE511AE2-6CEC-44D8-8EFB-A165BEB2F2E0}";
/// The TPM key that wraps the computer's share. A machine key: only SYSTEM and administrators
/// can use it.
const TPM_KEY: &str = "AirGlide Remote Unlock";
/// The companion's pipe, owned by SYSTEM (clients check). Interactive users may read and write
/// (0x12019b leaves out `FILE_CREATE_PIPE_INSTANCE`, so they cannot add a rival instance);
/// network logons are denied, and `PIPE_REJECT_REMOTE_CLIENTS` refuses remote clients as well.
const SERVICE_PIPE_SDDL: &str = "O:SYD:P(D;;GA;;;NU)(A;;0x12019b;;;IU)(A;;GA;;;SY)";
/// The provider's pipe: owned by and open to SYSTEM only (the sign-in screen runs as SYSTEM).
const PROVIDER_PIPE_SDDL: &str = "O:SYD:P(A;;GA;;;SY)";
/// A client must send its request within this long, so a silent one cannot tie up a thread. The
/// companion writes as soon as it connects; short, so silent local clients cannot hold every slot.
const READ_DEADLINE: Duration = Duration::from_millis(500);
/// Companion connections served at once; more are refused until one finishes.
const MAX_CLIENTS: usize = 8;
/// The enrollment folder: SYSTEM and administrators only, inherited by the file.
const FOLDER_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// How long to wait for Windows' verdict on a delivered password.
const VERDICT_WAIT: Duration = Duration::from_secs(10);
/// NTSTATUS values that mean "the password is wrong" (`STATUS_LOGON_FAILURE`,
/// `STATUS_WRONG_PASSWORD`). Anything else that is not success means it was not used.
const REFUSED: [u32; 2] = [0xC000_006D, 0xC000_006A];

struct Shared {
    vault: Mutex<Vault>,
    /// The provider's open pipe while an AirGlide tile is on the sign-in screen, and the session
    /// that sign-in screen belongs to.
    provider: Mutex<Option<(File, u32)>>,
    /// Sign-ins and unlocks the service manager reported: when, and in which session.
    signed_in: Mutex<Vec<(Instant, u32)>>,
    /// The enrollment folder is not one this service can trust (see [`folder_trusted`]).
    untrusted: bool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
static STATUS: AtomicIsize = AtomicIsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);
static CLIENTS: AtomicUsize = AtomicUsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs as a service, or in the console with `--console` (as SYSTEM, for testing).
pub fn run() {
    if std::env::args().nth(1).as_deref() == Some("--console") {
        serve();
        return;
    }
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: `table` is a null-terminated array that outlives the call, which returns only when
    // the service stops.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        eprintln!("Not started by the service manager. Use --console to run it by hand.");
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = wide(SERVICE_NAME);
    // SAFETY: `name` is a valid null-terminated string; `handler` matches LPHANDLER_FUNCTION_EX.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(handler), null()) };
    if handle.is_null() {
        return;
    }
    STATUS.store(handle as isize, Ordering::SeqCst);
    report(SERVICE_START_PENDING);
    report(SERVICE_RUNNING);
    serve();
    report(SERVICE_STOPPED);
}

fn report(state: SERVICE_STATUS_CURRENT_STATE) {
    let accepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SESSIONCHANGE
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepted,
        dwWin32ExitCode: NO_ERROR,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 0,
    };
    let handle = STATUS.load(Ordering::SeqCst) as *mut c_void;
    if !handle.is_null() {
        // SAFETY: `handle` came from RegisterServiceCtrlHandlerExW; `status` is a valid struct.
        unsafe { SetServiceStatus(handle, &raw const status) };
    }
}

unsafe extern "system" fn handler(
    control: u32,
    event: u32,
    data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP.store(true, Ordering::SeqCst);
            report(SERVICE_STOP_PENDING);
            // Wakes the companion pipe loop blocked in ConnectNamedPipe.
            let _ = File::open(SERVICE_PIPE);
            NO_ERROR
        }
        SERVICE_CONTROL_SESSIONCHANGE => {
            if (event == WTS_SESSION_LOGON || event == WTS_SESSION_UNLOCK)
                && !data.is_null()
                && let Some(shared) = SHARED.get()
            {
                // SAFETY: for SERVICE_CONTROL_SESSIONCHANGE the service manager passes a valid
                // WTSSESSION_NOTIFICATION for the duration of this call.
                let session = unsafe { (*data.cast::<WTSSESSION_NOTIFICATION>()).dwSessionId };
                lock(&shared.signed_in).push((Instant::now(), session));
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

fn serve() {
    let untrusted = !folder_trusted();
    let record = if untrusted {
        None
    } else {
        std::fs::read(record_path())
            .ok()
            .and_then(|b| decode_record(&b))
    };
    let shared = SHARED.get_or_init(|| Shared {
        vault: Mutex::new(Vault::new(record)),
        provider: Mutex::new(None),
        signed_in: Mutex::new(Vec::new()),
        untrusted,
    });
    // Both pipe names must be ours before anything else: if someone created one first, stop.
    let (Ok(mut companions), Ok(mut providers)) = (
        Listener::new(SERVICE_PIPE, SERVICE_PIPE_SDDL),
        Listener::new(PROVIDER_PIPE, PROVIDER_PIPE_SDDL),
    ) else {
        eprintln!("Another process holds the Remote Unlock pipe names; refusing to start.");
        return;
    };
    thread::spawn(move || {
        while !STOP.load(Ordering::SeqCst) {
            let Ok(mut pipe) = providers.accept() else {
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            let mut session = 0u32;
            // SAFETY: valid connected pipe handle; `session` receives the client's session id.
            let known = unsafe {
                GetNamedPipeClientSessionId(pipe.as_raw_handle() as HANDLE, &raw mut session)
            };
            // Tell the provider which account may show the "Unlock from phone" tile; with no
            // live enrollment it shows nothing.
            let sid = lock(&shared.vault).live_sid().map(str::to_owned);
            if known != 0
                && let Some(sid) = sid
                && write_frame(&mut pipe, 2, sid.as_bytes()).is_ok()
            {
                *lock(&shared.provider) = Some((pipe, session));
            }
        }
    });
    while !STOP.load(Ordering::SeqCst) {
        let Ok(pipe) = companions.accept() else {
            thread::sleep(Duration::from_secs(1));
            continue;
        };
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        if CLIENTS.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            CLIENTS.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        serve_one(shared, pipe);
    }
}

/// Answers one companion connection on its own thread. A client that has not sent its request
/// within [`READ_DEADLINE`] has its read cancelled, so it cannot hold a thread or the service.
fn serve_one(shared: &'static Shared, pipe: File) {
    let read = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&read);
    let worker = thread::spawn(move || {
        let _ = answer(shared, pipe, &done);
        CLIENTS.fetch_sub(1, Ordering::SeqCst);
    });
    thread::spawn(move || {
        let started = Instant::now();
        while !worker.is_finished() {
            if !read.load(Ordering::SeqCst) && started.elapsed() > READ_DEADLINE {
                // SAFETY: the worker's handle stays valid while its JoinHandle lives here; this
                // only cancels the blocking pipe read it is stuck in.
                unsafe { CancelSynchronousIo(worker.as_raw_handle() as HANDLE) };
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = worker.join();
    });
}

/// Answers one companion request: read it, then learn who sent it, then decide.
fn answer(shared: &Shared, mut pipe: File, read: &AtomicBool) -> io::Result<()> {
    let (kind, payload) = read_frame(&mut pipe)?;
    read.store(true, Ordering::SeqCst);
    let request = Request::decode(kind, &payload)?;
    let caller = caller(&pipe)?;
    let response = if shared.untrusted {
        // The folder could be swapped or redirected: neither read nor write anything there.
        match request {
            Request::Status => Response::Status(Status::Blocked),
            _ => Response::Error(Failure::Internal),
        }
    } else {
        let now = Instant::now();
        let mut vault = lock(&shared.vault);
        let console = lock(&shared.provider).as_ref().map(|(_, session)| *session);
        for (at, session) in lock(&shared.signed_in).drain(..) {
            // Only a sign-in on the screen our provider serves forgives failures.
            if console.is_none_or(|c| c == session) {
                vault.signed_in(at);
            }
        }
        let mut host = WindowsHost { shared };
        let (response, changed) = match PlatformTpm::open(TPM_KEY, NCRYPT_MACHINE_KEY_FLAG) {
            Ok(tpm) => vault.handle(&caller, request, now, &tpm, &mut host),
            Err(()) => vault.handle(&caller, request, now, &NoTpm, &mut host),
        };
        if changed {
            save(vault.record().map(encode_record))?;
        }
        response
    };
    let (kind, payload) = response.encode();
    write_frame(&mut pipe, kind, &payload)
}

/// One pipe name this service owns. The first instance is created with
/// `FILE_FLAG_FIRST_PIPE_INSTANCE`, which fails if anyone else created the name first; after
/// that a listening instance always exists, so the name never becomes free to take.
struct Listener {
    name: Vec<u16>,
    sddl: &'static str,
    listening: File,
}

impl Listener {
    fn new(name: &str, sddl: &'static str) -> io::Result<Self> {
        let name = wide(name);
        let listening = create_instance(&name, sddl, true)?;
        Ok(Self {
            name,
            sddl,
            listening,
        })
    }

    /// Waits for a client on the listening instance, opens the next one, and hands back the
    /// connected one.
    fn accept(&mut self) -> io::Result<File> {
        let handle = self.listening.as_raw_handle() as HANDLE;
        // SAFETY: synchronous connect on a valid pipe handle, no OVERLAPPED.
        let connected = unsafe { ConnectNamedPipe(handle, null_mut()) } != 0
            // SAFETY: reads this thread's last error.
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        let next = create_instance(&self.name, self.sddl, false)?;
        let current = std::mem::replace(&mut self.listening, next);
        if connected {
            Ok(current)
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

/// Creates one pipe instance with the access list `sddl`.
fn create_instance(name: &[u16], sddl: &str, first: bool) -> io::Result<File> {
    let sd = SecurityDescriptor::new(sddl)?;
    let attributes = sd.attributes();
    let flags = if first {
        PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        PIPE_ACCESS_DUPLEX
    };
    // SAFETY: valid null-terminated name and security attributes that outlive the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            &raw const attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is a pipe we own; the File takes ownership and closes it once.
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// The account at the other end of `pipe`, from its token.
fn caller(pipe: &File) -> io::Result<Caller> {
    let handle = pipe.as_raw_handle() as HANDLE;
    // SAFETY: valid connected pipe; undone by RevertToSelf below on every path.
    if unsafe { ImpersonateNamedPipeClient(handle) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // Only the token is read while impersonating. Clients allow identification only, and at that
    // level Windows refuses anything else (looking the account up included).
    let token = impersonated_token_user();
    // SAFETY: ends the impersonation started above.
    unsafe { RevertToSelf() };
    account(&token?)
}

/// The impersonated client's `TOKEN_USER` (512 bytes, 8-aligned) and the offset of its SID in
/// that buffer: Windows stores a pointer, which would dangle once the buffer is moved.
fn impersonated_token_user() -> io::Result<([u64; 64], usize)> {
    let mut token: HANDLE = null_mut();
    // SAFETY: GetCurrentThread is a pseudo-handle; `token` receives a handle closed below.
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // 512 bytes, 8-aligned: a TOKEN_USER followed by its SID.
    let mut buffer = [0u64; 64];
    let mut needed = 0u32;
    let size = u32::try_from(size_of_val(&buffer)).unwrap_or(0);
    // SAFETY: `buffer` holds `size` writable, aligned bytes; `token` is valid.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &raw mut needed,
        )
    };
    // SAFETY: closes the token opened above.
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the start of the aligned buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let offset = (sid as usize).wrapping_sub(buffer.as_ptr() as usize);
    if offset >= size_of_val(&buffer) {
        return Err(io::Error::other("the token's SID is outside its buffer"));
    }
    Ok((buffer, offset))
}

/// The SID and `DOMAIN\user` from an [`impersonated_token_user`] buffer.
fn account((buffer, offset): &([u64; 64], usize)) -> io::Result<Caller> {
    // SAFETY: `offset` was checked to lie inside this buffer, where Windows wrote the SID.
    let sid: PSID = unsafe { buffer.as_ptr().cast::<u8>().add(*offset).cast_mut().cast() };
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` points into `buffer`, alive here; the string is freed with LocalFree.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is a null-terminated string from ConvertSidToStringSidW.
    let sid_text = unsafe { from_wide_ptr(text) };
    // SAFETY: frees the string allocated by ConvertSidToStringSidW.
    unsafe { LocalFree(text.cast()) };
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut name_len, mut domain_len) = (256u32, 256u32);
    let mut kind: SID_NAME_USE = 0;
    // SAFETY: buffers match their lengths; `sid` is still valid.
    let ok = unsafe {
        LookupAccountSidW(
            null(),
            sid,
            name.as_mut_ptr(),
            &raw mut name_len,
            domain.as_mut_ptr(),
            &raw mut domain_len,
            &raw mut kind,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let name = String::from_utf16_lossy(name.get(..name_len as usize).unwrap_or_default());
    let domain = String::from_utf16_lossy(domain.get(..domain_len as usize).unwrap_or_default());
    Ok(Caller {
        sid: sid_text,
        user: format!("{domain}\\{name}"),
    })
}

/// # Safety
///
/// `p` must point to a null-terminated UTF-16 string.
unsafe fn from_wide_ptr(p: *const u16) -> String {
    let mut len = 0;
    // SAFETY: the caller guarantees a terminator, so every read up to it is in bounds.
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` elements were just read from `p`.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

/// A security descriptor parsed from SDDL, freed on drop.
struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    fn new(sddl: &str) -> io::Result<Self> {
        let text = wide(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: valid null-terminated SDDL; `sd` receives a LocalAlloc'd descriptor.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &raw mut sd,
                null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(sd))
        }
    }

    /// Security attributes pointing at this descriptor; valid while `self` lives.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0.cast()) };
    }
}

struct WindowsHost<'a> {
    shared: &'a Shared,
}

impl Host for WindowsHost<'_> {
    fn check_password(&self, user: &str, password: &str) -> Result<(), Failure> {
        let (domain, name) = user.split_once('\\').unwrap_or((".", user));
        let (domain, name) = (wide(domain), wide(name));
        let secret = Zeroizing::new(wide(password));
        let mut token: HANDLE = null_mut();
        // SAFETY: valid null-terminated strings; `token` is closed below when set.
        let ok = unsafe {
            LogonUserW(
                name.as_ptr(),
                domain.as_ptr(),
                secret.as_ptr(),
                LOGON32_LOGON_INTERACTIVE,
                LOGON32_PROVIDER_DEFAULT,
                &raw mut token,
            )
        } != 0;
        if ok {
            // SAFETY: closes the token LogonUserW returned.
            unsafe { CloseHandle(token) };
            return Ok(());
        }
        // SAFETY: reads this thread's last error, set by LogonUserW just above.
        password_failure(unsafe { GetLastError() })
    }

    fn policy_blocks(&self) -> bool {
        policy_blocks()
    }

    fn deliver(&mut self, credential: Credential) -> Delivery {
        let Some((mut pipe, console)) = lock(&self.shared.provider).take() else {
            return Delivery::NoScreen;
        };
        let payload = credential.encode();
        drop(credential);
        if write_frame(&mut pipe, 1, &payload).is_err() {
            return Delivery::NoScreen;
        }
        drop(payload);
        // Windows' verdict comes back on a helper thread, so a silent provider cannot hold the
        // service forever.
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let verdict = read_frame(&mut pipe)
                .ok()
                .and_then(|(_, p)| <[u8; 4]>::try_from(p.as_slice()).ok())
                .map(u32::from_le_bytes);
            let _ = tx.send(verdict);
        });
        let started = Instant::now();
        while started.elapsed() < VERDICT_WAIT {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Some(0)) => return Delivery::Accepted,
                Ok(Some(status)) if REFUSED.contains(&status) => return Delivery::Rejected,
                Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => return Delivery::NoScreen,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            // Windows does not always report success to the provider; the session unlocking
            // right after we delivered is the same verdict.
            let signed_in = lock(&self.shared.signed_in);
            if signed_in
                .iter()
                .any(|(t, session)| *t >= started && *session == console)
            {
                return Delivery::Accepted;
            }
        }
        Delivery::NoScreen
    }
}

/// What a failed `LogonUserW` means for setup: a wrong password, or an account Windows will not
/// check a password for at all (Windows Hello only, blank password, logon type not granted).
fn password_failure(error: u32) -> Result<(), Failure> {
    const LOGON_FAILURE: u32 = 1326;
    const ACCOUNT_RESTRICTION: u32 = 1327;
    const LOGON_TYPE_NOT_GRANTED: u32 = 1385;
    match error {
        LOGON_FAILURE => Err(Failure::WrongPassword),
        ACCOUNT_RESTRICTION | LOGON_TYPE_NOT_GRANTED => Err(Failure::PasswordSignInOff),
        _ => Err(Failure::Internal),
    }
}

/// Whether Group Policy's "Exclude credential providers" lists the AirGlide provider.
fn policy_blocks() -> bool {
    let key = wide(r"SOFTWARE\Policies\Microsoft\Windows\System");
    let value = wide("ExcludedCredentialProviders");
    let mut data = [0u16; 2048];
    let mut size = u32::try_from(size_of_val(&data)).unwrap_or(0);
    // SAFETY: valid key and value names; `data` holds `size` writable bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    match status {
        NO_ERROR => {
            let units = (size as usize / 2).min(data.len());
            let text = String::from_utf16_lossy(data.get(..units).unwrap_or_default());
            text.to_ascii_uppercase()
                .contains(&PROVIDER_CLSID.to_ascii_uppercase())
        }
        // A list too long to read: assume it may name us (fail closed).
        ERROR_BUFFER_OVERFLOW => true,
        _ => false,
    }
}

/// An RSA key in the TPM, through the Microsoft Platform Crypto Provider.
struct PlatformTpm(NCRYPT_KEY_HANDLE);

impl PlatformTpm {
    /// Opens the key `name`, creating it in the TPM on first use.
    fn open(name: &str, flags: NCRYPT_FLAGS) -> Result<Self, ()> {
        let mut provider: NCRYPT_PROV_HANDLE = 0;
        // SAFETY: `provider` receives a handle freed below.
        let opened =
            unsafe { NCryptOpenStorageProvider(&raw mut provider, MS_PLATFORM_CRYPTO_PROVIDER, 0) };
        if opened != 0 {
            return Err(());
        }
        let name = wide(name);
        let mut key: NCRYPT_KEY_HANDLE = 0;
        // SAFETY: valid provider and name; `key` receives a handle owned by the result.
        let mut status = unsafe { NCryptOpenKey(provider, &raw mut key, name.as_ptr(), 0, flags) };
        if status != 0 {
            // SAFETY: as above; creates the key, then finalizes it inside the TPM.
            status = unsafe {
                NCryptCreatePersistedKey(
                    provider,
                    &raw mut key,
                    BCRYPT_RSA_ALGORITHM,
                    name.as_ptr(),
                    0,
                    flags,
                )
            };
            if status == 0 {
                // SAFETY: `key` was just created.
                status = unsafe { NCryptFinalizeKey(key, 0) };
            }
        }
        // SAFETY: a key handle stays valid after its provider handle is freed.
        unsafe { NCryptFreeObject(provider) };
        if status == 0 { Ok(Self(key)) } else { Err(()) }
    }

    fn crypt(&self, input: &[u8], encrypt: bool) -> Result<Zeroizing<Vec<u8>>, ()> {
        let padding = BCRYPT_OAEP_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
            pbLabel: null_mut(),
            cbLabel: 0,
        };
        let pad: *const c_void = (&raw const padding).cast();
        let len = u32::try_from(input.len()).map_err(|_| ())?;
        let mut out = Zeroizing::new(vec![0u8; 512]);
        let cap = u32::try_from(out.len()).map_err(|_| ())?;
        let mut written = 0u32;
        // SAFETY: input and output buffers with their true lengths; `padding` outlives the call.
        let status = unsafe {
            if encrypt {
                NCryptEncrypt(
                    self.0,
                    input.as_ptr(),
                    len,
                    pad,
                    out.as_mut_ptr(),
                    cap,
                    &raw mut written,
                    NCRYPT_PAD_OAEP_FLAG,
                )
            } else {
                NCryptDecrypt(
                    self.0,
                    input.as_ptr(),
                    len,
                    pad,
                    out.as_mut_ptr(),
                    cap,
                    &raw mut written,
                    NCRYPT_PAD_OAEP_FLAG,
                )
            }
        };
        if status != 0 {
            return Err(());
        }
        out.truncate(written as usize);
        Ok(out)
    }
}

impl Drop for PlatformTpm {
    fn drop(&mut self) {
        // SAFETY: frees the key handle this value owns.
        unsafe { NCryptFreeObject(self.0) };
    }
}

impl Tpm for PlatformTpm {
    fn wrap(&self, data: &[u8]) -> Result<Vec<u8>, ()> {
        self.crypt(data, true).map(|v| v.to_vec())
    }

    fn unwrap(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()> {
        self.crypt(blob, false)
    }
}

/// No usable TPM: enrollment fails with "no TPM", and stored enrollments cannot unwrap.
struct NoTpm;

impl Tpm for NoTpm {
    fn wrap(&self, _: &[u8]) -> Result<Vec<u8>, ()> {
        Err(())
    }

    fn unwrap(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()> {
        Err(())
    }
}

fn folder() -> PathBuf {
    std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
        .join("AirGlide")
}

fn record_path() -> PathBuf {
    folder().join("unlock.bin")
}

/// The enrollment folder may be used if it does not exist yet (this service creates it, locked
/// down), or if it is a plain directory owned by SYSTEM or the Administrators group. A folder a
/// standard user created first, or a junction, could swap or redirect the files, so it is not.
fn folder_trusted() -> bool {
    let dir = folder();
    let Ok(meta) = std::fs::symlink_metadata(&dir) else {
        return true;
    };
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return false;
    }
    let path = wide(&dir.to_string_lossy());
    let mut owner: PSID = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: valid path; `owner` points into `sd`, released with LocalFree below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut sd,
        )
    };
    if status != 0 || owner.is_null() {
        return false;
    }
    // SAFETY: `owner` is a valid SID inside `sd`.
    let trusted = unsafe {
        IsWellKnownSid(owner, WinLocalSystemSid) != 0
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
    };
    // SAFETY: frees the descriptor GetNamedSecurityInfoW allocated.
    unsafe { LocalFree(sd.cast()) };
    trusted
}

/// Writes (or deletes) the enrollment. The folder is created SYSTEM-and-administrators-only.
fn save(record: Option<Vec<u8>>) -> io::Result<()> {
    let dir = folder();
    if !dir.exists() {
        let sd = SecurityDescriptor::new(FOLDER_SDDL)?;
        let attributes = sd.attributes();
        let path = wide(&dir.to_string_lossy());
        // SAFETY: valid path and security attributes that outlive the call.
        if unsafe { CreateDirectoryW(path.as_ptr(), &raw const attributes) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let path = record_path();
    match record {
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        Some(bytes) => {
            let tmp = path.with_extension("tmp");
            match std::fs::remove_file(&tmp) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(tmp, path)
        }
    }
}
