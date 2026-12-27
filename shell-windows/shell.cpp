#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <wrl.h>
#include <WebView2.h>
#include <algorithm>
#include <deque>
#include <mutex>
#include <string>
#include "bridge.h"

using Microsoft::WRL::Callback;
using Microsoft::WRL::ComPtr;
namespace {
constexpr UINT deliver = WM_APP + 1, trayEvent = WM_APP + 2, quitApp = WM_APP + 3;
constexpr auto windowClass = L"CodexUsageDesktopWindow";
constexpr auto title = L"CodexUsage";
UINT restoreMessage, taskbarCreated;
HWND window;
std::mutex gate;
HWND recipient; // Only accessed while gate is held.
ComPtr<ICoreWebView2Controller> controller;
ComPtr<ICoreWebView2> web;
NOTIFYICONDATAW tray{};
bool hasTray, testing, initialNavigation, nativeDrag, darkFrame;
int exitStatus;
std::wstring html;

struct Packet {
    uint32_t action;
    uint64_t id;
    std::string json;
};
// Window messages are wakeups only. Payloads never leave the process queue.
std::deque<Packet> packets;

std::wstring wide(const char* s) {
    const int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s, -1, nullptr, 0);
    if (n <= 1) return {};
    std::wstring out(static_cast<size_t>(n), 0);
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s, -1, out.data(), n);
    out.pop_back();
    return out;
}

std::string utf8(const wchar_t* s) {
    if (!s) return {};
    const int n = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s, -1, nullptr, 0, nullptr, nullptr);
    if (n <= 1) return {};
    std::string out(static_cast<size_t>(n), 0);
    WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s, -1, out.data(), n, nullptr, nullptr);
    out.pop_back();
    return out;
}

void post(const wchar_t* json) {
    if (web) web->PostWebMessageAsJson(json);
}
void postFrameState() {
    if (!web) return;
    std::wstring json = LR"({"v":1,"type":"event","event":"frame","data":{"maximized":)";
    json += IsZoomed(window) ? L"true" : L"false";
    json += nativeDrag ? LR"(,"nativeDrag":true}})" : LR"(,"nativeDrag":false}})";
    post(json.c_str());
}
int topGrip(HWND hwnd) {
    return IsZoomed(hwnd) ? 0 : MulDiv(5, GetDpiForWindow(hwnd), 96);
}
void show() {
    ShowWindow(window, IsIconic(window) ? SW_RESTORE : SW_SHOW);
    SetForegroundWindow(window);
    if (controller) controller->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
}
void installTray() {
    tray.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
    hasTray = Shell_NotifyIconW(NIM_ADD, &tray) != FALSE;
    if (hasTray) {
        tray.uVersion = NOTIFYICON_VERSION_4;
        if (!Shell_NotifyIconW(NIM_SETVERSION, &tray)) {
            Shell_NotifyIconW(NIM_DELETE, &tray);
            hasTray = false;
        }
    }
    if (!hasTray && !IsWindowVisible(window)) show();
    cu_core_tray(hasTray);
}
void trayMenu() {
    POINT pt{};
    GetCursorPos(&pt);
    HMENU menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, 1, L"打开用量面板");
    AppendMenuW(menu, MF_STRING, 2, L"立即刷新");
    AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
    AppendMenuW(menu, MF_STRING, 3, L"退出");
    SetMenuDefaultItem(menu, 1, FALSE);
    SetForegroundWindow(window);
    int command = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON,
                                    pt.x, pt.y, window, nullptr);
    DestroyMenu(menu);
    PostMessageW(window, WM_NULL, 0, 0);
    if (command == 1) show();
    if (command == 2) post(LR"({"v":1,"type":"event","event":"refresh"})");
    if (command == 3) PostMessageW(window, quitApp, 0, 0);
}

HRESULT choose(uint32_t action, std::string& out) {
    ComPtr<IFileDialog> dialog;
    HRESULT hr = CoCreateInstance(CLSID_FileOpenDialog, nullptr,
                                  CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&dialog));
    if (FAILED(hr)) return hr;
    FILEOPENDIALOGOPTIONS flags{};
    if (FAILED(hr = dialog->GetOptions(&flags))) return hr;
    flags |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT;
    flags |= FOS_FILEMUSTEXIST;
    if (action == Folder) {
        flags |= FOS_PICKFOLDERS;
        dialog->SetTitle(L"选择 Codex 数据目录");
    } else {
        COMDLG_FILTERSPEC type{L"Codex CLI", L"codex.exe"};
        dialog->SetFileTypes(1, &type);
        dialog->SetDefaultExtension(L"exe");
        dialog->SetFileName(L"codex.exe");
        dialog->SetTitle(L"选择可信的 codex.exe");
    }
    if (FAILED(hr = dialog->SetOptions(flags)) || FAILED(hr = dialog->Show(window))) return hr;
    ComPtr<IShellItem> item;
    if (FAILED(hr = dialog->GetResult(&item))) return hr;
    PWSTR path = nullptr;
    if (FAILED(hr = item->GetDisplayName(SIGDN_FILESYSPATH, &path))) return hr;
    out = utf8(path);
    CoTaskMemFree(path);
    return out.empty() ? E_INVALIDARG : S_OK;
}

// WebView2 already invokes this handler on the Win32 UI thread.
void windowCommand(const std::string& cmd) {
    if (cmd == "window:minimize") ShowWindow(window, SW_MINIMIZE);
    else if (cmd == "window:maximize") ShowWindow(window, IsZoomed(window) ? SW_RESTORE : SW_MAXIMIZE);
    else if (cmd == "window:close") PostMessageW(window, WM_CLOSE, 0, 0);
    else if (cmd == "window:quit") PostMessageW(window, quitApp, 0, 0);
    else if (cmd == "window:drag" && !nativeDrag && (GetAsyncKeyState(VK_LBUTTON) & 0x8000)) {
        POINT pt{};
        GetCursorPos(&pt);
        ReleaseCapture();
        PostMessageW(window, WM_NCLBUTTONDOWN, HTCAPTION, MAKELPARAM(pt.x, pt.y));
    } else if (cmd == "window:dark" || cmd == "window:light") {
        darkFrame = cmd == "window:dark";
        InvalidateRect(window, nullptr, FALSE);
        postFrameState();
    }
}

void handle(const Packet& p) {
    switch (p.action) {
    case Message: post(wide(p.json.c_str()).c_str()); break;
    case Folder:
    case Executable: {
        std::string path;
        const HRESULT hr = choose(p.action, path);
        const int status = hr == HRESULT_FROM_WIN32(ERROR_CANCELLED) ? 0 : SUCCEEDED(hr) ? 1 : -1;
        cu_core_dialog(p.id, status, path.c_str());
        break;
    }
    case Notify:
        if (hasTray && !testing) {
            tray.uFlags = NIF_INFO;
            tray.dwInfoFlags = NIIF_INFO;
            wcscpy_s(tray.szInfoTitle, L"CodexUsage · 额度提醒");
            wcscpy_s(tray.szInfo, L"有额度窗口剩余不足或等于 10%，打开面板查看。");
            Shell_NotifyIconW(NIM_MODIFY, &tray);
        }
        break;
    case TestPass:
    case TestFail:
        if (testing) {
            exitStatus = p.action == TestPass ? 0 : 8;
            PostMessageW(window, quitApp, 0, 0);
        }
        break;
    }
}

void bounds() {
    RECT rect{};
    if (controller && GetClientRect(window, &rect) && !IsIconic(window)) {
        rect.top = topGrip(window);
        controller->put_Bounds(rect);
    }
}
LRESULT CALLBACK proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == restoreMessage) { show(); return 0; }
    if (msg == taskbarCreated) { installTray(); return 0; }
    switch (msg) {
    case WM_NCCALCSIZE:
        if (wp) {
            // Keep the system's side and bottom resize borders. At maximized
            // size the top resize border lies outside the monitor's work area.
            auto& client = reinterpret_cast<NCCALCSIZE_PARAMS*>(lp)->rgrc[0];
            const LONG top = client.top;
            const LONG left = client.left;
            DefWindowProcW(hwnd, msg, wp, lp);
            client.top = top + (IsZoomed(hwnd) ? client.left - left : 0);
            return 0;
        }
        break;
    case WM_NCHITTEST: {
        POINT point{GET_X_LPARAM(lp), GET_Y_LPARAM(lp)};
        ScreenToClient(hwnd, &point);
        if (!IsZoomed(hwnd) && point.y < topGrip(hwnd)) {
            RECT client{};
            GetClientRect(hwnd, &client);
            const int corner = MulDiv(12, GetDpiForWindow(hwnd), 96);
            if (point.x < corner) return HTTOPLEFT;
            if (point.x >= client.right - corner) return HTTOPRIGHT;
            return HTTOP;
        }
        break;
    }
    case WM_PAINT: {
        PAINTSTRUCT paint{};
        HDC dc = BeginPaint(hwnd, &paint);
        // The WebView child starts below a thin native resize strip.
        SetDCBrushColor(dc, darkFrame ? RGB(26,32,48) : RGB(255,255,255));
        FillRect(dc, &paint.rcPaint, static_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
        EndPaint(hwnd, &paint);
        return 0;
    }
    case WM_CLOSE:
        if (!web || testing) DestroyWindow(hwnd);
        else ShowWindow(hwnd, hasTray ? SW_HIDE : SW_MINIMIZE);
        return 0;
    case quitApp: DestroyWindow(hwnd); return 0;
    case WM_GETMINMAXINFO: {
        auto size = &reinterpret_cast<MINMAXINFO*>(lp)->ptMinTrackSize;
        const auto dpi = GetDpiForWindow(hwnd);
        *size = {MulDiv(500, dpi, 96), MulDiv(620, dpi, 96)};
        return 0;
    }
    case WM_DPICHANGED: {
        auto r = reinterpret_cast<RECT*>(lp);
        SetWindowPos(hwnd, nullptr, r->left, r->top, r->right - r->left,
                     r->bottom - r->top, SWP_NOZORDER | SWP_NOACTIVATE);
        return 0;
    }
    case WM_MOVE:
        if (controller) controller->NotifyParentWindowPositionChanged();
        return 0;
    case WM_SIZE:
    case WM_SHOWWINDOW:
        if (controller) {
            controller->put_IsVisible(msg == WM_SIZE ? wp != SIZE_MINIMIZED && IsWindowVisible(hwnd) : wp != 0);
            bounds();
            if (msg == WM_SIZE && wp != SIZE_MINIMIZED) postFrameState();
        }
        break;
    case WM_SETFOCUS:
        if (controller) controller->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        return 0;
    case WM_TIMER:
        if (wp == 1 && testing) { exitStatus = 9; DestroyWindow(hwnd); }
        return 0;
    case trayEvent:
        switch (LOWORD(lp)) {
        case NIN_SELECT: case NIN_KEYSELECT: case NIN_BALLOONUSERCLICK: show(); break;
        case WM_CONTEXTMENU: trayMenu(); break;
        }
        return 0;
    case deliver: {
        Packet next{};
        {
            std::lock_guard<std::mutex> lock(gate);
            if (packets.empty()) return 0;
            next = std::move(packets.front());
            packets.pop_front();
        }
        handle(next);
        return 0;
    }
    case WM_DESTROY: {
        {
            std::lock_guard<std::mutex> lock(gate);
            recipient = nullptr;
            packets.clear();
        }
        if (hasTray) Shell_NotifyIconW(NIM_DELETE, &tray);
        if (controller) controller->Close();
        web.Reset();
        controller.Reset();
        window = nullptr;
        PostQuitMessage(exitStatus);
        return 0;
    }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

HRESULT failure(HRESULT hr) {
    if (window) {
        exitStatus = 4;
        if (!testing) MessageBoxW(window, L"无法初始化 WebView2。请检查运行时和本地应用数据目录权限。", title, MB_ICONERROR);
        PostMessageW(window, quitApp, 0, 0);
    }
    return FAILED(hr) ? hr : E_FAIL;
}

HRESULT attach(HRESULT result, ICoreWebView2Controller* c) {
    if (!window) return S_OK;
    if (FAILED(result) || !c) return failure(result);
    controller = c;
    ComPtr<ICoreWebView2Settings> settings;
    ComPtr<ICoreWebView2_4> web4;
    if (FAILED(c->get_CoreWebView2(&web)) || !web || FAILED(web.As(&web4)) ||
        FAILED(web->get_Settings(&settings))) return failure(E_FAIL);
    bounds();
    settings->put_AreDevToolsEnabled(FALSE);
    settings->put_AreDefaultContextMenusEnabled(FALSE);
    settings->put_AreHostObjectsAllowed(FALSE);
    settings->put_AreDefaultScriptDialogsEnabled(FALSE);
    settings->put_IsStatusBarEnabled(FALSE);
    ComPtr<ICoreWebView2Settings9> regions;
    nativeDrag = SUCCEEDED(settings.As(&regions)) &&
                 SUCCEEDED(regions->put_IsNonClientRegionSupportEnabled(TRUE));
    ComPtr<ICoreWebView2Settings3> shortcuts;
    if (SUCCEEDED(settings.As(&shortcuts))) shortcuts->put_AreBrowserAcceleratorKeysEnabled(FALSE);
    EventRegistrationToken token{};
    if (FAILED(web->add_NavigationStarting(Callback<ICoreWebView2NavigationStartingEventHandler>(
        [](ICoreWebView2*, ICoreWebView2NavigationStartingEventArgs* args)->HRESULT {
            if (!initialNavigation) args->put_Cancel(TRUE);
            initialNavigation = false;
            return S_OK;
        }).Get(), &token))) return failure(E_FAIL);
    if (FAILED(web->add_NewWindowRequested(Callback<ICoreWebView2NewWindowRequestedEventHandler>(
        [](ICoreWebView2*, ICoreWebView2NewWindowRequestedEventArgs* args)->HRESULT {
            return args->put_Handled(TRUE);
        }).Get(), &token))) return failure(E_FAIL);
    if (FAILED(web4->add_DownloadStarting(Callback<ICoreWebView2DownloadStartingEventHandler>(
        [](ICoreWebView2*, ICoreWebView2DownloadStartingEventArgs* args)->HRESULT {
            return args->put_Cancel(TRUE);
        }).Get(), &token))) return failure(E_FAIL);
    if (FAILED(web->add_WebMessageReceived(Callback<ICoreWebView2WebMessageReceivedEventHandler>(
        [](ICoreWebView2*, ICoreWebView2WebMessageReceivedEventArgs* args)->HRESULT {
            PWSTR source = nullptr;
            const bool valid = SUCCEEDED(args->get_Source(&source)) && source && wcscmp(source,L"about:blank")==0;
            CoTaskMemFree(source);
            if (!valid) return S_OK;
            PWSTR s = nullptr;
            if (SUCCEEDED(args->TryGetWebMessageAsString(&s)) && s && wcsnlen_s(s,16385)<=16384) {
                auto json = utf8(s);
                if (json.rfind("window:", 0) == 0) windowCommand(json);
                else if (!cu_core_dispatch(json.c_str())) post(LR"({"v":1,"type":"event","event":"busy"})");
            }
            CoTaskMemFree(s);
            return S_OK;
        }).Get(), &token))) return failure(E_FAIL);
    initialNavigation = true;
    HRESULT hr = web->NavigateToString(html.c_str());
    return FAILED(hr) ? failure(hr) : S_OK;
}

int run(const wchar_t* profile) {
    PWSTR version = nullptr;
    HRESULT hr = GetAvailableCoreWebView2BrowserVersionString(nullptr, &version);
    const bool installed = SUCCEEDED(hr) && version;
    CoTaskMemFree(version);
    if (!installed) {
        if (!testing && MessageBoxW(nullptr, L"未检测到 Microsoft Edge WebView2 运行时。打开微软官方下载页？",
            title, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES)
            ShellExecuteW(nullptr,L"open",L"https://developer.microsoft.com/microsoft-edge/webview2/",nullptr,nullptr,SW_SHOWNORMAL);
        return 3;
    }
    HINSTANCE instance = GetModuleHandleW(nullptr);
    WNDCLASSW wc{};
    wc.hInstance = instance;
    wc.lpfnWndProc = proc;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hIcon = LoadIconW(instance, MAKEINTRESOURCEW(1));
    wc.lpszClassName = testing ? L"CodexUsageSmokeWindow" : windowClass;
    wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_WINDOW+1);
    if (!RegisterClassW(&wc)) return 2;
    RECT work{};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
    const int dpi = GetDpiForSystem();
    const int w  = std::min<int>(MulDiv(940,dpi,96), work.right-work.left);
    const int h  = std::min<int>(MulDiv(820,dpi,96), work.bottom-work.top);
    window = CreateWindowExW(0,wc.lpszClassName,title,WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        (work.left+work.right-w)/2,(work.top+work.bottom-h)/2,w,h,nullptr,nullptr,instance,nullptr);
    if (!window) return 2;
    // Force the custom non-client layout before Windows paints the first frame.
    SetWindowPos(window, nullptr, 0, 0, 0, 0,
                 SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    {
        std::lock_guard<std::mutex> lock(gate);
        recipient = window;
    }
    ShowWindow(window,SW_SHOWNORMAL);
    tray.cbSize = sizeof(tray);
    tray.hWnd = window;
    tray.uID = 1;
    tray.hIcon = wc.hIcon;
    tray.uCallbackMessage = trayEvent;
    wcscpy_s(tray.szTip, title);
    installTray();
    if (testing) {exitStatus = 9; SetTimer(window,1,20000,nullptr);}
    hr = CreateCoreWebView2EnvironmentWithOptions(nullptr,profile,nullptr,
        Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(
            [](HRESULT result, ICoreWebView2Environment* env)->HRESULT {
                if (!window) return S_OK;
                if (FAILED(result) || !env) return failure(result);
                HRESULT r = env->CreateCoreWebView2Controller(window,
                    Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(attach).Get());
                return FAILED(r) ? failure(r) : S_OK;
            }).Get());
    if (FAILED(hr)) failure(hr);
    MSG msg{};
    while (GetMessageW(&msg,nullptr,0,0)>0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return exitStatus;
}
} // namespace

extern "C" void cu_host_emit(uint32_t action, uint64_t id, const char* json) noexcept {
    try {
        Packet packet{action,id,json ? json : ""};
        std::lock_guard<std::mutex> lock(gate);
        if (!recipient || packets.size() >= 256) return;
        packets.push_back(std::move(packet));
        if (!PostMessageW(recipient,deliver,0,0)) packets.pop_back();
    } catch (...) {
        // Allocation failure cannot cross the language boundary. The UI times out.
    }
}

extern "C" int cu_shell_main(const char* page, const wchar_t* profile, int smoke) {
    testing = smoke != 0;
    restoreMessage = RegisterWindowMessageW(L"CodexUsageDesktop.Restore");
    taskbarCreated = RegisterWindowMessageW(L"TaskbarCreated");
    HANDLE mutex = CreateMutexW(nullptr,FALSE,testing ? L"Local\\CodexUsageSmoke" : L"Local\\CodexUsageDesktop");
    if (!mutex) return 2;
    if (GetLastError() == ERROR_ALREADY_EXISTS) {
        HWND existing = nullptr;
        for (int i=0; i<40 && !existing; ++i) {
            existing = FindWindowW(testing ? L"CodexUsageSmokeWindow" : windowClass,nullptr);
            if (!existing) Sleep(50);
        }
        if (existing) {
            DWORD pid = 0;
            GetWindowThreadProcessId(existing,&pid);
            AllowSetForegroundWindow(pid);
            PostMessageW(existing,restoreMessage,0,0);
        }
        CloseHandle(mutex);
        return existing && !testing ? 0 : 2;
    }
    if (FAILED(CoInitializeEx(nullptr,COINIT_APARTMENTTHREADED))) {CloseHandle(mutex); return 2;}
    int status = 2;
    try {
        html = wide(page);
        status = run(profile);
    } catch (...) {
        if (window) DestroyWindow(window);
    }
    CoUninitialize();
    CloseHandle(mutex);
    return status;
}
