// AirGlide sign-in provider (Windows credential provider), Phase 1.
//
// Shows an "Unlock from phone" tile for the one account the AirGlide Remote Unlock service says
// is enrolled. It never sees a key or the phone: it waits on a SYSTEM-only named pipe for the
// service, which sends the password only after a fresh, single-use, biometric-approved
// challenge. The provider packs it the way Windows expects (KERB_INTERACTIVE_UNLOCK_LOGON,
// protected with CredProtect), wipes its copy, and reports Windows' verdict back. It never
// filters or hides other sign-in options, so the password and PIN tiles always stay available.
//
// Structure follows Microsoft's credential provider sample (Windows-classic-samples,
// CredentialProvider), reduced to one non-interactive tile.

// Windows 10 and later: the sign-in provider fields (logo, label) need these.
#define _WIN32_WINNT 0x0A00
#define NTDDI_VERSION 0x0A000000
#ifndef UNICODE
#define UNICODE
#endif
#define WIN32_NO_STATUS
#include <windows.h>
#undef WIN32_NO_STATUS
#include <ntstatus.h>
#include <initguid.h>
#include <credentialprovider.h>
#include <propkey.h>
#include <shlguid.h>
#include <shlwapi.h>
#include <wincred.h>
#define SECURITY_WIN32
#include <security.h>
#include <ntsecapi.h>
#include <aclapi.h>
#include <sddl.h>
#include <new>
#include <string>

#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "credui.lib")
#pragma comment(lib, "gdi32.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "secur32.lib")
#pragma comment(lib, "shlwapi.lib")

// {DE511AE2-6CEC-44D8-8EFB-A165BEB2F2E0}: also in companion/unlock/src/windows.rs.
DEFINE_GUID(CLSID_AirGlideProvider, 0xde511ae2, 0x6cec, 0x44d8, 0x8e, 0xfb, 0xa1, 0x65, 0xbe,
            0xb2, 0xf2, 0xe0);

// A password the service sent and nobody used is wiped after this long, so a later click on the
// tile cannot submit it.
static const ULONGLONG kPasswordLifetimeMs = 15000;
static const wchar_t* kPipe = L"\\\\.\\pipe\\AirGlideUnlock.provider";

static LONG g_refs = 0;

enum Field { FieldImage, FieldTitle, FieldStatus, FieldCount };

static const CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR kFields[FieldCount] = {
    {FieldImage, CPFT_TILE_IMAGE, const_cast<wchar_t*>(L"Image"), CPFG_CREDENTIAL_PROVIDER_LOGO},
    {FieldTitle, CPFT_LARGE_TEXT, const_cast<wchar_t*>(L"AirGlide"), CPFG_CREDENTIAL_PROVIDER_LABEL},
    {FieldStatus, CPFT_SMALL_TEXT, const_cast<wchar_t*>(L"Status"), GUID_NULL},
};

static const wchar_t* kTitle = L"Unlock from phone";
static const wchar_t* kWaiting = L"Open AirGlide on your phone and tap Unlock.";

// Pipe frames: kind u8, length u16 LE, payload. Same format as companion/src/unlock_ipc.rs.
// The pipe is opened for overlapped I/O: the listener thread reads while LogonUI's thread writes
// the verdict, and synchronous I/O on one handle would make the write wait for the read. A read
// also ends at once when `stop` is signalled, so shutting down never waits on the service.
static bool Transfer(HANDLE pipe, void* buffer, DWORD size, bool write, DWORD* done, HANDLE stop) {
    OVERLAPPED io = {};
    io.hEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    if (!io.hEvent) return false;
    BOOL ok = write ? WriteFile(pipe, buffer, size, nullptr, &io)
                    : ReadFile(pipe, buffer, size, nullptr, &io);
    if (!ok && GetLastError() != ERROR_IO_PENDING) {
        CloseHandle(io.hEvent);
        return false;
    }
    if (stop) {
        HANDLE events[2] = {io.hEvent, stop};
        if (WaitForMultipleObjects(2, events, FALSE, INFINITE) != WAIT_OBJECT_0) {
            CancelIoEx(pipe, &io);
            GetOverlappedResult(pipe, &io, done, TRUE);
            CloseHandle(io.hEvent);
            return false;
        }
    }
    ok = GetOverlappedResult(pipe, &io, done, TRUE);
    CloseHandle(io.hEvent);
    return ok && *done > 0;
}

static bool ReadExact(HANDLE pipe, void* buffer, DWORD size, HANDLE stop) {
    BYTE* p = static_cast<BYTE*>(buffer);
    while (size > 0) {
        DWORD got = 0;
        if (!Transfer(pipe, p, size, false, &got, stop)) return false;
        p += got;
        size -= got;
    }
    return true;
}

static bool ReadFrame(HANDLE pipe, BYTE* kind, std::string* payload, HANDLE stop) {
    BYTE head[3];
    if (!ReadExact(pipe, head, 3, stop)) return false;
    DWORD len = head[1] | (head[2] << 8);
    if (len > 4096) return false;
    payload->assign(len, '\0');
    if (len > 0 && !ReadExact(pipe, &(*payload)[0], len, stop)) return false;
    *kind = head[0];
    return true;
}

static void WriteVerdict(HANDLE pipe, NTSTATUS status) {
    BYTE frame[7] = {1, 4, 0};
    DWORD value = static_cast<DWORD>(status);
    memcpy(frame + 3, &value, 4);
    DWORD written = 0;
    Transfer(pipe, frame, sizeof frame, true, &written, nullptr);
}

// Whether the pipe was created by the Remote Unlock service. Owner SYSTEM: a user who created a
// pipe of the same name while the service was down cannot make it look like SYSTEM's. (The test
// build expects the harness, which runs as the current user.)
static bool FromService(HANDLE pipe) {
    PSID owner = nullptr;
    PSECURITY_DESCRIPTOR sd = nullptr;
    if (GetSecurityInfo(pipe, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &owner, nullptr,
                        nullptr, nullptr, &sd) != ERROR_SUCCESS || !owner) {
        return false;
    }
    bool ok = IsWellKnownSid(owner, WinLocalSystemSid) != FALSE;
    LocalFree(sd);
    return ok;
}

static std::wstring Widen(const std::string& utf8) {
    if (utf8.empty()) return std::wstring();
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(),
                                static_cast<int>(utf8.size()), nullptr, 0);
    if (n <= 0) return std::wstring();
    std::wstring out(n, L'\0');
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), static_cast<int>(utf8.size()),
                        &out[0], n);
    return out;
}

static void Wipe(std::string* s) {
    if (!s->empty()) SecureZeroMemory(&(*s)[0], s->size());
    s->clear();
}

static void Wipe(std::wstring* s) {
    if (!s->empty()) SecureZeroMemory(&(*s)[0], s->size() * sizeof(wchar_t));
    s->clear();
}

// Packs a KERB_INTERACTIVE_UNLOCK_LOGON into one CoTaskMem buffer, string pointers turned into
// offsets from its start, as LSA expects for a serialized credential.
static HRESULT PackLogon(CREDENTIAL_PROVIDER_USAGE_SCENARIO scenario, const std::wstring& domain,
                         const std::wstring& user, const std::wstring& password, BYTE** out,
                         DWORD* outSize) {
    DWORD cbDomain = static_cast<DWORD>(domain.size() * sizeof(wchar_t));
    DWORD cbUser = static_cast<DWORD>(user.size() * sizeof(wchar_t));
    DWORD cbPassword = static_cast<DWORD>(password.size() * sizeof(wchar_t));
    if (cbDomain > 0xFFFE || cbUser > 0xFFFE || cbPassword > 0xFFFE) return E_INVALIDARG;
    DWORD size = sizeof(KERB_INTERACTIVE_UNLOCK_LOGON) + cbDomain + cbUser + cbPassword;
    BYTE* buffer = static_cast<BYTE*>(CoTaskMemAlloc(size));
    if (!buffer) return E_OUTOFMEMORY;
    ZeroMemory(buffer, size);
    auto* kiul = reinterpret_cast<KERB_INTERACTIVE_UNLOCK_LOGON*>(buffer);
    KERB_INTERACTIVE_LOGON* logon = &kiul->Logon;
    logon->MessageType =
        scenario == CPUS_UNLOCK_WORKSTATION ? KerbWorkstationUnlockLogon : KerbInteractiveLogon;
    BYTE* cursor = buffer + sizeof(KERB_INTERACTIVE_UNLOCK_LOGON);
    auto place = [&](UNICODE_STRING* field, const std::wstring& text, DWORD bytes) {
        field->Length = static_cast<USHORT>(bytes);
        field->MaximumLength = static_cast<USHORT>(bytes);
        if (bytes > 0) memcpy(cursor, text.data(), bytes);
        field->Buffer = reinterpret_cast<PWSTR>(cursor - buffer);
        cursor += bytes;
    };
    place(&logon->LogonDomainName, domain, cbDomain);
    place(&logon->UserName, user, cbUser);
    place(&logon->Password, password, cbPassword);
    *out = buffer;
    *outSize = size;
    return S_OK;
}

static HRESULT NegotiatePackage(ULONG* package) {
    HANDLE lsa = nullptr;
    NTSTATUS status = LsaConnectUntrusted(&lsa);
    if (status != STATUS_SUCCESS) return HRESULT_FROM_NT(status);
    LSA_STRING name;
    name.Buffer = const_cast<PCHAR>(NEGOSSP_NAME_A);
    name.Length = static_cast<USHORT>(strlen(NEGOSSP_NAME_A));
    name.MaximumLength = name.Length + 1;
    status = LsaLookupAuthenticationPackage(lsa, &name, package);
    LsaDeregisterLogonProcess(lsa);
    return status == STATUS_SUCCESS ? S_OK : HRESULT_FROM_NT(status);
}

// The tile image: a cobalt square (the brand's primary-container tone), 192 px.
static HBITMAP TileBitmap() {
    const int side = 192;
    BITMAPINFO info = {};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = side;
    info.bmiHeader.biHeight = -side;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    void* bits = nullptr;
    HBITMAP bitmap = CreateDIBSection(nullptr, &info, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (bitmap && bits) {
        DWORD* px = static_cast<DWORD*>(bits);
        for (int i = 0; i < side * side; ++i) px[i] = 0xFF2E32B5;
    }
    return bitmap;
}

class Provider;

class Credential : public ICredentialProviderCredential2 {
  public:
    Credential(Provider* provider, ICredentialProviderUser* user, const std::wstring& sid);

    // IUnknown
    IFACEMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    IFACEMETHODIMP_(ULONG) Release() override {
        LONG n = InterlockedDecrement(&refs_);
        if (n == 0) delete this;
        return n;
    }
    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (riid == IID_IUnknown || riid == IID_ICredentialProviderCredential ||
            riid == IID_ICredentialProviderCredential2) {
            *ppv = static_cast<ICredentialProviderCredential2*>(this);
            AddRef();
            return S_OK;
        }
        return E_NOINTERFACE;
    }

    // ICredentialProviderCredential
    IFACEMETHODIMP Advise(ICredentialProviderCredentialEvents* events) override;
    IFACEMETHODIMP UnAdvise() override;
    IFACEMETHODIMP SetSelected(BOOL* autoLogon) override;
    IFACEMETHODIMP SetDeselected() override;
    IFACEMETHODIMP GetFieldState(DWORD field, CREDENTIAL_PROVIDER_FIELD_STATE* state,
                                 CREDENTIAL_PROVIDER_FIELD_INTERACTIVE_STATE* interactive) override {
        if (field >= FieldCount || !state || !interactive) return E_INVALIDARG;
        *state = field == FieldStatus ? CPFS_DISPLAY_IN_SELECTED_TILE : CPFS_DISPLAY_IN_BOTH;
        *interactive = CPFIS_NONE;
        return S_OK;
    }
    IFACEMETHODIMP GetStringValue(DWORD field, PWSTR* value) override {
        if (!value) return E_POINTER;
        if (field == FieldTitle) return SHStrDupW(kTitle, value);
        if (field == FieldStatus) return SHStrDupW(kWaiting, value);
        return E_INVALIDARG;
    }
    IFACEMETHODIMP GetBitmapValue(DWORD field, HBITMAP* bitmap) override {
        if (field != FieldImage || !bitmap) return E_INVALIDARG;
        *bitmap = TileBitmap();
        return *bitmap ? S_OK : E_OUTOFMEMORY;
    }
    IFACEMETHODIMP GetCheckboxValue(DWORD, BOOL*, PWSTR*) override { return E_NOTIMPL; }
    IFACEMETHODIMP GetSubmitButtonValue(DWORD, DWORD*) override { return E_NOTIMPL; }
    IFACEMETHODIMP GetComboBoxValueCount(DWORD, DWORD*, DWORD*) override { return E_NOTIMPL; }
    IFACEMETHODIMP GetComboBoxValueAt(DWORD, DWORD, PWSTR*) override { return E_NOTIMPL; }
    IFACEMETHODIMP SetStringValue(DWORD, PCWSTR) override { return E_NOTIMPL; }
    IFACEMETHODIMP SetCheckboxValue(DWORD, BOOL) override { return E_NOTIMPL; }
    IFACEMETHODIMP SetComboBoxSelectedValue(DWORD, DWORD) override { return E_NOTIMPL; }
    IFACEMETHODIMP CommandLinkClicked(DWORD) override { return E_NOTIMPL; }
    IFACEMETHODIMP GetSerialization(CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE* response,
                                    CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION* serialization,
                                    PWSTR* statusText, CREDENTIAL_PROVIDER_STATUS_ICON* icon) override;
    IFACEMETHODIMP ReportResult(NTSTATUS status, NTSTATUS substatus, PWSTR* statusText,
                                CREDENTIAL_PROVIDER_STATUS_ICON* icon) override;

    // ICredentialProviderCredential2
    IFACEMETHODIMP GetUserSid(PWSTR* sid) override { return SHStrDupW(sid_.c_str(), sid); }

    // The provider is going away: LogonUI may still hold this credential for a moment.
    void Detach() { provider_ = nullptr; }

  private:
    ~Credential();
    LONG refs_ = 1;
    Provider* provider_;
    ICredentialProviderUser* user_;
    std::wstring sid_;
    ICredentialProviderCredentialEvents* events_ = nullptr;
};

class Provider : public ICredentialProvider, public ICredentialProviderSetUserArray {
  public:
    Provider() {
        InterlockedIncrement(&g_refs);
        InitializeCriticalSection(&lock_);
    }

    // IUnknown
    IFACEMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    IFACEMETHODIMP_(ULONG) Release() override {
        LONG n = InterlockedDecrement(&refs_);
        if (n == 0) delete this;
        return n;
    }
    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (riid == IID_IUnknown || riid == IID_ICredentialProvider) {
            *ppv = static_cast<ICredentialProvider*>(this);
        } else if (riid == IID_ICredentialProviderSetUserArray) {
            *ppv = static_cast<ICredentialProviderSetUserArray*>(this);
        } else {
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }

    // ICredentialProvider
    IFACEMETHODIMP SetUsageScenario(CREDENTIAL_PROVIDER_USAGE_SCENARIO scenario, DWORD) override {
        // Sign-in and unlock only: never credential UI, change password or UAC.
        if (scenario != CPUS_LOGON && scenario != CPUS_UNLOCK_WORKSTATION) return E_NOTIMPL;
        scenario_ = scenario;
        return S_OK;
    }
    IFACEMETHODIMP SetSerialization(const CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION*) override {
        return E_NOTIMPL;
    }
    IFACEMETHODIMP Advise(ICredentialProviderEvents* events, UINT_PTR context) override {
        EnterCriticalSection(&lock_);
        if (events_) events_->Release();
        events_ = events;
        if (events_) events_->AddRef();
        context_ = context;
        LeaveCriticalSection(&lock_);
        StartListening();
        return S_OK;
    }
    // LogonUI calls this before letting go of the provider: stop listening, forget everything.
    IFACEMETHODIMP UnAdvise() override {
        stop_ = true;
        if (stopEvent_) SetEvent(stopEvent_);
        EnterCriticalSection(&lock_);
        if (events_) events_->Release();
        events_ = nullptr;
        Wipe(&password_);
        LeaveCriticalSection(&lock_);
        return S_OK;
    }
    IFACEMETHODIMP GetFieldDescriptorCount(DWORD* count) override {
        if (!count) return E_POINTER;
        *count = FieldCount;
        return S_OK;
    }
    IFACEMETHODIMP GetFieldDescriptorAt(DWORD index,
                                        CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (index >= FieldCount) return E_INVALIDARG;
        auto* copy = static_cast<CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR*>(
            CoTaskMemAlloc(sizeof(CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR)));
        if (!copy) return E_OUTOFMEMORY;
        *copy = kFields[index];
        HRESULT hr = SHStrDupW(kFields[index].pszLabel, &copy->pszLabel);
        if (FAILED(hr)) {
            CoTaskMemFree(copy);
            return hr;
        }
        *out = copy;
        return S_OK;
    }
    IFACEMETHODIMP GetCredentialCount(DWORD* count, DWORD* defaultIndex,
                                      BOOL* autoLogon) override {
        if (!count || !defaultIndex || !autoLogon) return E_POINTER;
        EnterCriticalSection(&lock_);
        EnsureCredential();
        *count = credential_ ? 1 : 0;
        bool ready = credential_ && FreshPassword();
        *defaultIndex = ready ? 0 : CREDENTIAL_PROVIDER_NO_DEFAULT;
        *autoLogon = ready ? TRUE : FALSE;
        LeaveCriticalSection(&lock_);
        return S_OK;
    }
    IFACEMETHODIMP GetCredentialAt(DWORD index, ICredentialProviderCredential** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        EnterCriticalSection(&lock_);
        HRESULT hr = E_INVALIDARG;
        if (index == 0 && credential_) hr = credential_->QueryInterface(IID_PPV_ARGS(out));
        LeaveCriticalSection(&lock_);
        return hr;
    }

    // ICredentialProviderSetUserArray
    IFACEMETHODIMP SetUserArray(ICredentialProviderUserArray* users) override {
        EnterCriticalSection(&lock_);
        if (users_) users_->Release();
        users_ = users;
        if (users_) users_->AddRef();
        LeaveCriticalSection(&lock_);
        return S_OK;
    }

    // Called by the credential: the password, once, and only while fresh.
    bool TakePassword(std::wstring* password) {
        EnterCriticalSection(&lock_);
        bool ok = FreshPassword();
        if (ok) password->swap(password_);
        Wipe(&password_);
        LeaveCriticalSection(&lock_);
        return ok;
    }
    // The user picked another way to sign in: the waiting password is not for that.
    void Forget() {
        EnterCriticalSection(&lock_);
        Wipe(&password_);
        LeaveCriticalSection(&lock_);
    }
    void Verdict(NTSTATUS status) {
        EnterCriticalSection(&lock_);
        if (pipe_ != INVALID_HANDLE_VALUE) WriteVerdict(pipe_, status);
        LeaveCriticalSection(&lock_);
    }
    CREDENTIAL_PROVIDER_USAGE_SCENARIO Scenario() const { return scenario_; }

  private:
    // The listening thread holds a reference, so by the time this runs it has ended: there is
    // nothing to wait for, and LogonUI can never hang here.
    ~Provider() {
        if (thread_) CloseHandle(thread_);
        if (stopEvent_) CloseHandle(stopEvent_);
        if (credential_) {
            credential_->Detach();
            credential_->Release();
        }
        if (users_) users_->Release();
        if (events_) events_->Release();
        Wipe(&password_);
        DeleteCriticalSection(&lock_);
        InterlockedDecrement(&g_refs);
    }

    // Under lock_: a password the service sent within the last kPasswordLifetimeMs. An older one
    // is wiped here.
    bool FreshPassword() {
        if (password_.empty()) return false;
        if (GetTickCount64() - passwordAt_ < kPasswordLifetimeMs) return true;
        Wipe(&password_);
        return false;
    }

    void StartListening() {
        if (thread_ || stop_) return;
        if (!stopEvent_) stopEvent_ = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        if (!stopEvent_) return;
        AddRef();  // Released by the thread as it ends.
        thread_ = CreateThread(nullptr, 0, &Provider::Listen, this, 0, nullptr);
        if (!thread_) Release();
    }

    // Background thread: connect to the service, learn the enrolled account, then wait for a
    // password. Each change tells LogonUI to ask again (CredentialsChanged).
    static DWORD WINAPI Listen(void* self) {
        auto* p = static_cast<Provider*>(self);
        while (!p->stop_) {
            HANDLE pipe =
                CreateFileW(kPipe, GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING,
                            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                            nullptr);
            if (pipe != INVALID_HANDLE_VALUE && !FromService(pipe)) {
                CloseHandle(pipe);
                pipe = INVALID_HANDLE_VALUE;
            }
            if (pipe == INVALID_HANDLE_VALUE) {
                WaitForSingleObject(p->stopEvent_, 1000);
                continue;
            }
            EnterCriticalSection(&p->lock_);
            p->pipe_ = pipe;
            LeaveCriticalSection(&p->lock_);
            BYTE kind = 0;
            std::string payload;
            while (!p->stop_ && ReadFrame(pipe, &kind, &payload, p->stopEvent_)) {
                if (kind == 2) {
                    p->SetEnrolled(Widen(payload));
                } else if (kind == 1) {
                    p->SetCredential(&payload);
                }
                Wipe(&payload);
            }
            EnterCriticalSection(&p->lock_);
            p->pipe_ = INVALID_HANDLE_VALUE;
            Wipe(&p->password_);
            LeaveCriticalSection(&p->lock_);
            CloseHandle(pipe);
            p->Changed();
        }
        p->Release();
        return 0;
    }

    void SetEnrolled(const std::wstring& sid) {
        EnterCriticalSection(&lock_);
        sid_ = sid;
        LeaveCriticalSection(&lock_);
        Changed();
    }

    // Payload: SID length u16 LE, SID, password (UTF-8). Kept only for the enrolled account.
    void SetCredential(std::string* payload) {
        if (payload->size() < 2) return;
        size_t len = static_cast<BYTE>((*payload)[0]) | (static_cast<BYTE>((*payload)[1]) << 8);
        if (payload->size() < 2 + len) return;
        std::wstring sid = Widen(payload->substr(2, len));
        std::string utf8 = payload->substr(2 + len);
        std::wstring password = Widen(utf8);
        Wipe(&utf8);
        EnterCriticalSection(&lock_);
        if (!sid.empty() && sid == sid_) {
            Wipe(&password_);
            password_.swap(password);
            passwordAt_ = GetTickCount64();
        }
        LeaveCriticalSection(&lock_);
        Wipe(&password);
        Changed();
    }

    void Changed() {
        if (stop_) return;
        EnterCriticalSection(&lock_);
        ICredentialProviderEvents* events = events_;
        UINT_PTR context = context_;
        if (events) events->AddRef();
        LeaveCriticalSection(&lock_);
        if (events) {
            events->CredentialsChanged(context);
            events->Release();
        }
    }

    // Under lock_: the tile exists only for the enrolled account, when Windows lists it.
    void EnsureCredential() {
        if (credential_ || sid_.empty() || !users_) return;
        DWORD count = 0;
        if (FAILED(users_->GetCount(&count))) return;
        for (DWORD i = 0; i < count && !credential_; ++i) {
            ICredentialProviderUser* user = nullptr;
            if (FAILED(users_->GetAt(i, &user))) continue;
            PWSTR sid = nullptr;
            if (SUCCEEDED(user->GetSid(&sid)) && sid && sid_ == sid) {
                credential_ = new (std::nothrow) Credential(this, user, sid_);
            }
            CoTaskMemFree(sid);
            user->Release();
        }
    }

    LONG refs_ = 1;
    CRITICAL_SECTION lock_;
    CREDENTIAL_PROVIDER_USAGE_SCENARIO scenario_ = CPUS_INVALID;
    ICredentialProviderEvents* events_ = nullptr;
    UINT_PTR context_ = 0;
    ICredentialProviderUserArray* users_ = nullptr;
    Credential* credential_ = nullptr;
    std::wstring sid_;
    std::wstring password_;
    HANDLE pipe_ = INVALID_HANDLE_VALUE;
    ULONGLONG passwordAt_ = 0;
    HANDLE thread_ = nullptr;
    HANDLE stopEvent_ = nullptr;
    volatile bool stop_ = false;
};

Credential::Credential(Provider* provider, ICredentialProviderUser* user, const std::wstring& sid)
    : provider_(provider), user_(user), sid_(sid) {
    user_->AddRef();
}

Credential::~Credential() {
    if (events_) events_->Release();
    user_->Release();
}

IFACEMETHODIMP Credential::Advise(ICredentialProviderCredentialEvents* events) {
    if (events_) events_->Release();
    events_ = events;
    if (events_) events_->AddRef();
    return S_OK;
}

IFACEMETHODIMP Credential::UnAdvise() {
    if (events_) events_->Release();
    events_ = nullptr;
    return S_OK;
}

IFACEMETHODIMP Credential::SetDeselected() {
    if (provider_) provider_->Forget();
    return S_OK;
}

IFACEMETHODIMP Credential::SetSelected(BOOL* autoLogon) {
    if (!autoLogon) return E_POINTER;
    *autoLogon = FALSE;
    return S_OK;
}

IFACEMETHODIMP Credential::GetSerialization(
    CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE* response,
    CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION* serialization, PWSTR* statusText,
    CREDENTIAL_PROVIDER_STATUS_ICON* icon) {
    if (!response || !serialization) return E_POINTER;
    if (statusText) *statusText = nullptr;
    if (icon) *icon = CPSI_NONE;
    *response = CPGSR_NO_CREDENTIAL_NOT_FINISHED;
    std::wstring password;
    if (!provider_ || !provider_->TakePassword(&password)) {
        if (statusText) SHStrDupW(kWaiting, statusText);
        return S_OK;
    }
    // The name Windows itself lists for this account: DOMAIN\user, or MicrosoftAccount\address.
    PWSTR qualified = nullptr;
    HRESULT hr = user_->GetStringValue(PKEY_Identity_QualifiedUserName, &qualified);
    if (FAILED(hr) || !qualified) {
        Wipe(&password);
        return FAILED(hr) ? hr : E_FAIL;
    }
    std::wstring name(qualified);
    CoTaskMemFree(qualified);
    size_t slash = name.find(L'\\');
    std::wstring domain = slash == std::wstring::npos ? L"." : name.substr(0, slash);
    std::wstring user = slash == std::wstring::npos ? name : name.substr(slash + 1);

    // CredProtect, as Microsoft's sample does for sign-in and unlock; LSA unprotects it.
    std::wstring sealed;
    DWORD sealedLen = 0;
    CRED_PROTECTION_TYPE kind = CredUnprotected;
    CredProtectW(FALSE, &password[0], static_cast<DWORD>(password.size() + 1), nullptr, &sealedLen,
                 &kind);
    if (sealedLen > 0) {
        sealed.assign(sealedLen, L'\0');
        if (CredProtectW(FALSE, &password[0], static_cast<DWORD>(password.size() + 1), &sealed[0],
                         &sealedLen, &kind)) {
            sealed.resize(wcslen(sealed.c_str()));
        } else {
            Wipe(&sealed);
        }
    }
    if (sealed.empty()) sealed = password;
    Wipe(&password);

    BYTE* buffer = nullptr;
    DWORD size = 0;
    hr = PackLogon(provider_->Scenario(), domain, user, sealed, &buffer, &size);
    Wipe(&sealed);
    if (FAILED(hr)) return hr;
    ULONG package = 0;
    hr = NegotiatePackage(&package);
    if (FAILED(hr)) {
        SecureZeroMemory(buffer, size);
        CoTaskMemFree(buffer);
        return hr;
    }
    serialization->ulAuthenticationPackage = package;
    serialization->clsidCredentialProvider = CLSID_AirGlideProvider;
    serialization->rgbSerialization = buffer;
    serialization->cbSerialization = size;
    *response = CPGSR_RETURN_CREDENTIAL_FINISHED;
    return S_OK;
}

IFACEMETHODIMP Credential::ReportResult(NTSTATUS status, NTSTATUS, PWSTR* statusText,
                                        CREDENTIAL_PROVIDER_STATUS_ICON* icon) {
    if (statusText) *statusText = nullptr;
    if (icon) *icon = CPSI_NONE;
    if (provider_) provider_->Verdict(status);
    return S_OK;
}

class Factory : public IClassFactory {
  public:
    IFACEMETHODIMP_(ULONG) AddRef() override { return 2; }
    IFACEMETHODIMP_(ULONG) Release() override { return 1; }
    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (riid == IID_IUnknown || riid == IID_IClassFactory) {
            *ppv = static_cast<IClassFactory*>(this);
            return S_OK;
        }
        return E_NOINTERFACE;
    }
    IFACEMETHODIMP CreateInstance(IUnknown* outer, REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (outer) return CLASS_E_NOAGGREGATION;
        Provider* provider = new (std::nothrow) Provider();
        if (!provider) return E_OUTOFMEMORY;
        HRESULT hr = provider->QueryInterface(riid, ppv);
        provider->Release();
        return hr;
    }
    IFACEMETHODIMP LockServer(BOOL lock) override {
        if (lock) {
            InterlockedIncrement(&g_refs);
        } else {
            InterlockedDecrement(&g_refs);
        }
        return S_OK;
    }
};

static Factory g_factory;

STDAPI DllCanUnloadNow() { return g_refs > 0 ? S_FALSE : S_OK; }

STDAPI DllGetClassObject(REFCLSID clsid, REFIID riid, void** ppv) {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (clsid != CLSID_AirGlideProvider) return CLASS_E_CLASSNOTAVAILABLE;
    return g_factory.QueryInterface(riid, ppv);
}

BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, void*) {
    if (reason == DLL_PROCESS_ATTACH) DisableThreadLibraryCalls(module);
    return TRUE;
}
