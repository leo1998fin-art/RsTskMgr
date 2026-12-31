use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_BINARY, REG_EXPAND_SZ,
    REG_SZ, RegCloseKey, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, QueryServiceConfigW, QUERY_SERVICE_CONFIGW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_PAUSED, SERVICE_PAUSE_PENDING,
    SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING,
    SERVICE_STATE_ALL, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_WIN32, StartServiceW,
};
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess,
    GetPriorityClass, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    OpenProcess, OpenProcessToken, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_TERMINATE, ProcessPowerThrottling, REALTIME_PRIORITY_CLASS, SetPriorityClass,
    SetProcessInformation, TerminateProcess,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, ShellExecuteExW, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_NOTOPMOST, HWND_TOPMOST, SW_SHOWNORMAL, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};

use crate::types::{ActionResult, GpuMetric, ServiceEntry, StartupEntry};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_slice(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

pub fn apply_window_style(hwnd_raw: isize, dark: bool, always_on_top: bool) {
    let hwnd = hwnd_raw as HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE = 20
        let use_dark: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            &use_dark as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2
        let corner: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            &corner as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        // DWMWA_SYSTEMBACKDROP_TYPE = 38, DWMSBT_MAINWINDOW (Mica) = 2
        let backdrop: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            38,
            &backdrop as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let insert_after = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        // Set titlebar & taskbar icon from embedded resource ID 1
        let hinst = GetModuleHandleW(null());
        if !hinst.is_null() {
            let icon = windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW(
                hinst,
                1usize as *const u16,
            );
            if !icon.is_null() {
                const WM_SETICON: u32 = 0x0080;
                const ICON_SMALL: usize = 0;
                const ICON_BIG: usize = 1;
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                    hwnd,
                    WM_SETICON,
                    ICON_SMALL,
                    icon as isize,
                );
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                    hwnd,
                    WM_SETICON,
                    ICON_BIG,
                    icon as isize,
                );
            }
        }
    }
}

pub fn set_always_on_top(hwnd_raw: isize, always_on_top: bool) {
    let hwnd = hwnd_raw as HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let insert_after = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn relaunch_as_admin() -> ActionResult {
    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(e) => {
            return ActionResult {
                ok: false,
                message: format!("Не удалось определить путь к exe: {e}"),
            };
        }
    };
    let verb = to_wide("runas");
    let file = to_wide(&exe);
    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
    };
    if res > 32 {
        ActionResult {
            ok: true,
            message: "Запрос прав администратора отправлен".to_string(),
        }
    } else {
        ActionResult {
            ok: false,
            message: "Не удалось получить права администратора (UAC отменён)".to_string(),
        }
    }
}

pub fn get_process_snapshot_meta() -> (HashMap<u32, usize>, HashMap<u32, Vec<u32>>) {
    let mut threads: HashMap<u32, usize> = HashMap::new();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return (threads, children);
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                let ppid = entry.th32ParentProcessID;
                threads.insert(pid, entry.cntThreads as usize);
                if ppid != 0 && ppid != pid {
                    children.entry(ppid).or_default().push(pid);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    (threads, children)
}

pub fn get_process_priority_label(pid: u32) -> String {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return "—".to_string();
        }
        let cls = GetPriorityClass(h);
        CloseHandle(h);
        match cls {
            REALTIME_PRIORITY_CLASS => "Реального времени",
            HIGH_PRIORITY_CLASS => "Высокий",
            ABOVE_NORMAL_PRIORITY_CLASS => "Выше среднего",
            NORMAL_PRIORITY_CLASS => "Обычный",
            BELOW_NORMAL_PRIORITY_CLASS => "Ниже среднего",
            IDLE_PRIORITY_CLASS => "Низкий",
            _ => "—",
        }
        .to_string()
    }
}

pub fn kill_process(pid: u32) -> ActionResult {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            let err = GetLastError();
            return ActionResult {
                ok: false,
                message: format!("Нет доступа к процессу PID {pid} (код {err}). Попробуйте от имени администратора."),
            };
        }
        let ok = TerminateProcess(h, 1);
        let err = GetLastError();
        CloseHandle(h);
        if ok != 0 {
            ActionResult {
                ok: true,
                message: format!("Процесс PID {pid} завершён"),
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Не удалось завершить PID {pid} (код {err})"),
            }
        }
    }
}

pub fn kill_process_tree(root_pid: u32) -> ActionResult {
    let (_, children_map) = get_process_snapshot_meta();
    let mut order = Vec::new();
    let mut stack = vec![root_pid];
    let mut seen = std::collections::HashSet::new();
    while let Some(p) = stack.pop() {
        if !seen.insert(p) {
            continue;
        }
        order.push(p);
        if let Some(kids) = children_map.get(&p) {
            for &k in kids {
                stack.push(k);
            }
        }
    }
    order.reverse(); // kill leaves first
    let mut killed = 0usize;
    let mut failed = 0usize;
    for pid in order {
        let r = kill_process(pid);
        if r.ok {
            killed += 1;
        } else {
            failed += 1;
        }
    }
    if killed > 0 {
        ActionResult {
            ok: true,
            message: if failed == 0 {
                format!("Дерево процессов завершено ({killed})")
            } else {
                format!("Завершено: {killed}, ошибок доступа: {failed}")
            },
        }
    } else {
        ActionResult {
            ok: false,
            message: format!("Не удалось завершить дерево PID {root_pid}"),
        }
    }
}

type NtSuspendResumeFn = unsafe extern "system" fn(HANDLE) -> i32;

pub fn suspend_resume_process(pid: u32, suspend: bool) -> ActionResult {
    unsafe {
        let ntdll = to_wide("ntdll.dll");
        let h_mod = GetModuleHandleW(ntdll.as_ptr());
        if h_mod.is_null() {
            return ActionResult {
                ok: false,
                message: "Не удалось получить ntdll.dll".to_string(),
            };
        }
        let fn_name = if suspend {
            b"NtSuspendProcess\0".as_ptr()
        } else {
            b"NtResumeProcess\0".as_ptr()
        };
        let proc_addr = GetProcAddress(h_mod, fn_name);
        let Some(addr) = proc_addr else {
            return ActionResult {
                ok: false,
                message: "Функция NtSuspendProcess/NtResumeProcess недоступна".to_string(),
            };
        };
        let func: NtSuspendResumeFn = std::mem::transmute(addr);
        let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if h.is_null() {
            let err = GetLastError();
            return ActionResult {
                ok: false,
                message: format!("Нет доступа к PID {pid} (код {err})"),
            };
        }
        let status = func(h);
        CloseHandle(h);
        if status >= 0 {
            ActionResult {
                ok: true,
                message: if suspend {
                    format!("Процесс PID {pid} приостановлен")
                } else {
                    format!("Процесс PID {pid} возобновлён")
                },
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Ошибка NTSTATUS 0x{status:X} для PID {pid}"),
            }
        }
    }
}

pub fn set_process_priority(pid: u32, level: &str) -> ActionResult {
    let class = match level {
        "realtime" => REALTIME_PRIORITY_CLASS,
        "high" => HIGH_PRIORITY_CLASS,
        "above_normal" => ABOVE_NORMAL_PRIORITY_CLASS,
        "normal" => NORMAL_PRIORITY_CLASS,
        "below_normal" => BELOW_NORMAL_PRIORITY_CLASS,
        "idle" => IDLE_PRIORITY_CLASS,
        _ => {
            return ActionResult {
                ok: false,
                message: format!("Неизвестный приоритет: {level}"),
            };
        }
    };
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            let err = GetLastError();
            return ActionResult {
                ok: false,
                message: format!("Нет доступа для смены приоритета PID {pid} (код {err})"),
            };
        }
        let ok = SetPriorityClass(h, class);
        let err = GetLastError();
        CloseHandle(h);
        if ok != 0 {
            ActionResult {
                ok: true,
                message: format!("Приоритет PID {pid} изменён"),
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Ошибка смены приоритета PID {pid} (код {err})"),
            }
        }
    }
}

pub fn set_efficiency_mode(pid: u32, enable: bool) -> ActionResult {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            let err = GetLastError();
            return ActionResult {
                ok: false,
                message: format!("Нет доступа к PID {pid} (код {err})"),
            };
        }
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if enable {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        let ok_throttle = SetProcessInformation(
            h,
            ProcessPowerThrottling,
            &state as *const _ as *const _,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
        let prio = if enable {
            IDLE_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        let _ = SetPriorityClass(h, prio);
        let err = GetLastError();
        CloseHandle(h);
        if ok_throttle != 0 {
            ActionResult {
                ok: true,
                message: if enable {
                    format!("Режим эффективности включён для PID {pid}")
                } else {
                    format!("Режим эффективности выключен для PID {pid}")
                },
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Не удалось переключить режим эффективности (код {err})"),
            }
        }
    }
}

pub fn open_file_location(path: &str) -> ActionResult {
    if path.is_empty() {
        return ActionResult {
            ok: false,
            message: "Путь к файлу недоступен".to_string(),
        };
    }
    let clean = path.trim_matches('"');
    if !Path::new(clean).exists() {
        return ActionResult {
            ok: false,
            message: format!("Файл не найден: {clean}"),
        };
    }
    let res = Command::new("explorer.exe")
        .arg(format!("/select,{clean}"))
        .spawn();
    match res {
        Ok(_) => ActionResult {
            ok: true,
            message: "Открыто в Проводнике".to_string(),
        },
        Err(e) => ActionResult {
            ok: false,
            message: format!("Не удалось открыть Проводник: {e}"),
        },
    }
}

pub fn open_file_properties(path: &str) -> ActionResult {
    if path.is_empty() {
        return ActionResult {
            ok: false,
            message: "Путь к файлу недоступен".to_string(),
        };
    }
    let verb = to_wide("properties");
    let file = to_wide(path.trim_matches('"'));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = 0x0000_000C; // SEE_MASK_INVOKEIDLIST
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) != 0 {
            ActionResult {
                ok: true,
                message: "Свойства открыты".to_string(),
            }
        } else {
            ActionResult {
                ok: false,
                message: "Не удалось открыть свойства файла".to_string(),
            }
        }
    }
}

pub fn search_web_process(name: &str) -> ActionResult {
    let encoded: String = name
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let url = format!("https://www.google.com/search?q=windows+process+{encoded}");
    let verb = to_wide("open");
    let file = to_wide(&url);
    let res = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
    };
    if res > 32 {
        ActionResult {
            ok: true,
            message: format!("Поиск {name} открыт в браузере"),
        }
    } else {
        ActionResult {
            ok: false,
            message: "Не удалось открыть браузер".to_string(),
        }
    }
}

pub fn query_nvidia_gpu() -> Option<GpuMetric> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,clocks.gr,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
    if parts.len() < 4 {
        return None;
    }
    let name = parts[0].to_string();
    let util = parts[1].parse::<f32>().unwrap_or(0.0);
    let mem_used = parts[2].parse::<f64>().unwrap_or(0.0);
    let mem_total = parts[3].parse::<f64>().unwrap_or(0.0);
    let temp = parts.get(4).and_then(|s| s.parse::<f32>().ok());
    let clock = parts.get(5).and_then(|s| s.parse::<u32>().ok());
    let power = parts.get(6).and_then(|s| s.parse::<f32>().ok());

    Some(GpuMetric {
        name,
        available: true,
        utilization_percent: util.clamp(0.0, 100.0),
        mem_used_mb: mem_used,
        mem_total_mb: mem_total,
        temperature_c: temp,
        clock_mhz: clock,
        power_w: power,
        source: "NVIDIA NVML/SMI".to_string(),
    })
}

fn read_startup_approved(root: HKEY, subkey: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let wide_sub = to_wide(subkey);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return map;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 512];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u8; 64];
            let mut data_len = data_buf.len() as u32;
            let mut val_type = 0u32;
            let rc = RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            );
            if rc != 0 {
                break;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if val_type == REG_BINARY && data_len >= 1 {
                // First byte even (0x02, 0x06) => enabled; odd (0x03, 0x01) => disabled
                let enabled = (data_buf[0] & 1) == 0;
                map.insert(name, enabled);
            }
            index += 1;
        }
        RegCloseKey(hkey);
    }
    map
}

fn read_run_key(
    root: HKEY,
    run_subkey: &str,
    approved_subkey: &str,
    scope: &str,
    location_label: &str,
    out: &mut Vec<StartupEntry>,
) {
    let approved = read_startup_approved(root, approved_subkey);
    let wide_sub = to_wide(run_subkey);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 512];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u8; 4096];
            let mut data_len = data_buf.len() as u32;
            let mut val_type = 0u32;
            let rc = RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            );
            if rc != 0 {
                break;
            }
            if val_type == REG_SZ || val_type == REG_EXPAND_SZ {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let u16_len = (data_len as usize) / 2;
                let u16_slice =
                    std::slice::from_raw_parts(data_buf.as_ptr() as *const u16, u16_len);
                let cmd = from_wide_slice(u16_slice);
                let enabled = *approved.get(&name).unwrap_or(&true);
                let exe_path = extract_exe_path(&cmd);
                let impact = estimate_startup_impact(&exe_path, &cmd);
                out.push(StartupEntry {
                    id: format!("{scope}|{approved_subkey}|{name}"),
                    name,
                    command: cmd,
                    location: location_label.to_string(),
                    scope: scope.to_string(),
                    enabled,
                    exe_path,
                    impact,
                });
            }
            index += 1;
        }
        RegCloseKey(hkey);
    }
}

fn extract_exe_path(cmd: &str) -> String {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
    }
    if let Some(pos) = trimmed.to_lowercase().find(".exe") {
        return trimmed[..pos + 4].to_string();
    }
    trimmed.split_whitespace().next().unwrap_or("").to_string()
}

fn estimate_startup_impact(exe_path: &str, cmd: &str) -> String {
    let lower = format!("{exe_path} {cmd}").to_lowercase();
    if lower.contains("discord")
        || lower.contains("steam")
        || lower.contains("epic")
        || lower.contains("chrome")
        || lower.contains("edge")
        || lower.contains("teams")
        || lower.contains("spotify")
        || lower.contains("onedrive")
    {
        "Высокое".to_string()
    } else if lower.contains("update") || lower.contains("helper") || lower.contains("nvidia") {
        "Среднее".to_string()
    } else {
        "Низкое".to_string()
    }
}

pub fn get_startup_entries() -> Vec<StartupEntry> {
    let mut entries = Vec::new();
    read_run_key(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        "HKCU",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    );
    read_run_key(
        HKEY_LOCAL_MACHINE,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        "HKLM",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    );
    read_run_key(
        HKEY_LOCAL_MACHINE,
        r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        "HKLM32",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    );

    if let Ok(appdata) = std::env::var("APPDATA") {
        let folder = Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        let approved = read_startup_approved(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        );
        if let Ok(rd) = std::fs::read_dir(&folder) {
            for item in rd.flatten() {
                let p = item.path();
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let enabled = *approved.get(fname).unwrap_or(&true);
                    let full = p.to_string_lossy().to_string();
                    entries.push(StartupEntry {
                        id: format!(
                            "Folder|Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder|{fname}"
                        ),
                        name: p
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(fname)
                            .to_string(),
                        command: full.clone(),
                        location: folder.to_string_lossy().to_string(),
                        scope: "Folder".to_string(),
                        enabled,
                        exe_path: full,
                        impact: "Среднее".to_string(),
                    });
                }
            }
        }
    }

    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    entries
}

pub fn set_startup_enabled(id: &str, enable: bool) -> ActionResult {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    if parts.len() != 3 {
        return ActionResult {
            ok: false,
            message: "Некорректный идентификатор записи автозагрузки".to_string(),
        };
    }
    let scope = parts[0];
    let subkey = parts[1];
    let name = parts[2];
    let root = if scope == "HKLM" || scope == "HKLM32" {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let wide_sub = to_wide(subkey);
    let wide_name = to_wide(name);
    let mut data = [0u8; 12];
    data[0] = if enable { 0x02 } else { 0x03 };

    unsafe {
        let mut hkey: HKEY = null_mut();
        let rc = RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_READ | KEY_WRITE, &mut hkey);
        if rc != 0 {
            return ActionResult {
                ok: false,
                message: format!(
                    "Нет прав на изменение автозагрузки ({name}, код {rc}). Запустите от имени администратора."
                ),
            };
        }
        // Keep existing bytes if present
        let mut existing_len = data.len() as u32;
        let mut val_type = 0u32;
        let _ = RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            null_mut(),
            &mut val_type,
            data.as_mut_ptr(),
            &mut existing_len,
        );
        data[0] = if enable { 0x02 } else { 0x03 };
        let rc_set = RegSetValueExW(
            hkey,
            wide_name.as_ptr(),
            0,
            REG_BINARY,
            data.as_ptr(),
            data.len() as u32,
        );
        RegCloseKey(hkey);
        if rc_set == 0 {
            ActionResult {
                ok: true,
                message: if enable {
                    format!("Автозагрузка включена: {name}")
                } else {
                    format!("Автозагрузка отключена: {name}")
                },
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Ошибка записи в реестр (код {rc_set})"),
            }
        }
    }
}

pub fn list_services() -> Vec<ServiceEntry> {
    let mut result = Vec::new();
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return result;
        }
        let mut bytes_needed = 0u32;
        let mut services_returned = 0u32;
        let mut resume_handle = 0u32;
        let _ = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            null_mut(),
            0,
            &mut bytes_needed,
            &mut services_returned,
            &mut resume_handle,
            null(),
        );
        if bytes_needed == 0 {
            CloseServiceHandle(scm);
            return result;
        }
        let mut buf = vec![0u8; bytes_needed as usize];
        resume_handle = 0;
        let ok = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            buf.as_mut_ptr(),
            bytes_needed,
            &mut bytes_needed,
            &mut services_returned,
            &mut resume_handle,
            null(),
        );
        if ok != 0 {
            let entries = std::slice::from_raw_parts(
                buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                services_returned as usize,
            );
            for s in entries {
                let name = from_wide_ptr(s.lpServiceName);
                let display_name = from_wide_ptr(s.lpDisplayName);
                let status = match s.ServiceStatusProcess.dwCurrentState {
                    SERVICE_RUNNING => "Выполняется",
                    SERVICE_START_PENDING => "Запускается",
                    SERVICE_STOP_PENDING => "Останавливается",
                    SERVICE_PAUSED => "Пауза",
                    SERVICE_PAUSE_PENDING => "Приостановка",
                    _ => "Остановлена",
                }
                .to_string();
                let pid = s.ServiceStatusProcess.dwProcessId;
                let mut start_type = "—".to_string();
                let wide_name = to_wide(&name);
                let sh = OpenServiceW(scm, wide_name.as_ptr(), SERVICE_QUERY_CONFIG);
                if !sh.is_null() {
                    let mut cfg_needed = 0u32;
                    let _ = QueryServiceConfigW(sh, null_mut(), 0, &mut cfg_needed);
                    if cfg_needed > 0 && cfg_needed < 65536 {
                        let mut cfg_buf = vec![0u8; cfg_needed as usize];
                        if QueryServiceConfigW(
                            sh,
                            cfg_buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW,
                            cfg_needed,
                            &mut cfg_needed,
                        ) != 0
                        {
                            let cfg = &*(cfg_buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                            start_type = match cfg.dwStartType {
                                SERVICE_AUTO_START => "Автоматически",
                                SERVICE_DEMAND_START => "Вручную",
                                SERVICE_DISABLED => "Отключена",
                                _ => "Системная",
                            }
                            .to_string();
                        }
                    }
                    CloseServiceHandle(sh);
                }
                result.push(ServiceEntry {
                    name,
                    display_name,
                    status,
                    start_type,
                    pid,
                });
            }
        }
        CloseServiceHandle(scm);
    }
    result.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
    result
}

pub fn control_service(name: &str, action: &str) -> ActionResult {
    unsafe {
        let access = match action {
            "start" => SERVICE_START,
            "stop" => SERVICE_STOP,
            "restart" => SERVICE_START | SERVICE_STOP,
            _ => {
                return ActionResult {
                    ok: false,
                    message: format!("Неизвестное действие со службой: {action}"),
                };
            }
        };
        let scm = OpenSCManagerW(null(), null(), 0x0001); // SC_MANAGER_CONNECT
        if scm.is_null() {
            return ActionResult {
                ok: false,
                message: "Не удалось подключиться к диспетчеру служб".to_string(),
            };
        }
        let wide_name = to_wide(name);
        let sh = OpenServiceW(scm, wide_name.as_ptr(), access);
        if sh.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            return ActionResult {
                ok: false,
                message: format!(
                    "Нет прав на управление службой {name} (код {err}). Запустите от имени администратора."
                ),
            };
        }
        let mut res = ActionResult {
            ok: false,
            message: String::new(),
        };
        match action {
            "start" => {
                if StartServiceW(sh, 0, null()) != 0 {
                    res = ActionResult {
                        ok: true,
                        message: format!("Служба {name} запущена"),
                    };
                } else {
                    res = ActionResult {
                        ok: false,
                        message: format!("Не удалось запустить {name} (код {})", GetLastError()),
                    };
                }
            }
            "stop" => {
                let mut status = std::mem::zeroed();
                if ControlService(sh, SERVICE_CONTROL_STOP, &mut status) != 0 {
                    res = ActionResult {
                        ok: true,
                        message: format!("Служба {name} остановлена"),
                    };
                } else {
                    res = ActionResult {
                        ok: false,
                        message: format!("Не удалось остановить {name} (код {})", GetLastError()),
                    };
                }
            }
            "restart" => {
                let mut status = std::mem::zeroed();
                let _ = ControlService(sh, SERVICE_CONTROL_STOP, &mut status);
                std::thread::sleep(std::time::Duration::from_millis(600));
                if StartServiceW(sh, 0, null()) != 0 {
                    res = ActionResult {
                        ok: true,
                        message: format!("Служба {name} перезапущена"),
                    };
                } else {
                    res = ActionResult {
                        ok: false,
                        message: format!("Не удалось перезапустить {name} (код {})", GetLastError()),
                    };
                }
            }
            _ => {}
        }
        CloseServiceHandle(sh);
        CloseServiceHandle(scm);
        res
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn extract_exe_icon_data_url(exe_path: &str) -> Option<String> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    };
    use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetFileInfoW(
            pszpath: *const u16,
            dwfileattributes: u32,
            psfi: *mut SHFILEINFOW,
            cbfileinfo: u32,
            uflags: u32,
        ) -> usize;
    }

    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() || !Path::new(clean).exists() {
        return None;
    }

    let wide = to_wide(clean);
    unsafe {
        let mut shfi: SHFILEINFOW = std::mem::zeroed();
        let res = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || shfi.hIcon.is_null() {
            return None;
        }
        let hicon = shfi.hIcon;

        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 {
            DestroyIcon(hicon);
            return None;
        }
        let hbm = ii.hbmColor;
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask as _);
        }
        if hbm.is_null() {
            DestroyIcon(hicon);
            return None;
        }

        let mut bm: BITMAP = std::mem::zeroed();
        if GetObjectW(hbm as _, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _)
            == 0
        {
            DeleteObject(hbm as _);
            DestroyIcon(hicon);
            return None;
        }
        let w = bm.bmWidth.clamp(1, 64);
        let h = bm.bmHeight.clamp(1, 64);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: h, // bottom-up for BMP
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let pixel_bytes = (w * h * 4) as usize;
        let mut pixels = vec![0u8; pixel_bytes];
        let hdc = CreateCompatibleDC(null_mut());
        let rows = GetDIBits(
            hdc,
            hbm,
            0,
            h as u32,
            pixels.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        DeleteDC(hdc);
        DeleteObject(hbm as _);
        DestroyIcon(hicon);

        if rows == 0 {
            return None;
        }

        // Pack 32-bit BMP (14-byte file header + 40-byte DIB header + BGRA pixels)
        let file_size = (54 + pixel_bytes) as u32;
        let mut bmp = Vec::with_capacity(file_size as usize);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&file_size.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&w.to_le_bytes());
        bmp.extend_from_slice(&h.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&pixels);

        Some(format!("data:image/bmp;base64,{}", base64_encode(&bmp)))
    }
}

pub fn delete_startup_entry(id: &str) -> ActionResult {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    if parts.len() != 3 {
        return ActionResult {
            ok: false,
            message: "Некорректный идентификатор записи автозагрузки".to_string(),
        };
    }
    let scope = parts[0];
    let name = parts[2];

    if scope == "Folder" {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = Path::new(&appdata)
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
                .join(name);
            return match std::fs::remove_file(&p) {
                Ok(_) => ActionResult {
                    ok: true,
                    message: format!("Удалено из автозагрузки: {name}"),
                },
                Err(e) => ActionResult {
                    ok: false,
                    message: format!("Ошибка удаления файла: {e}"),
                },
            };
        }
        return ActionResult {
            ok: false,
            message: "Не удалось определить папку автозагрузки".to_string(),
        };
    }

    let (root, run_subkey) = match scope {
        "HKLM" => (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run"),
        "HKLM32" => (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        ),
        _ => (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run"),
    };
    let wide_sub = to_wide(run_subkey);
    let wide_name = to_wide(name);
    unsafe {
        let mut hkey: HKEY = null_mut();
        let rc = RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if rc != 0 {
            return ActionResult {
                ok: false,
                message: format!("Нет прав на удаление автозагрузки ({name}, код {rc})"),
            };
        }
        let del_rc = RegDeleteValueW(hkey, wide_name.as_ptr());
        RegCloseKey(hkey);
        if del_rc == 0 {
            ActionResult {
                ok: true,
                message: format!("Удалено из автозагрузки: {name}"),
            }
        } else {
            ActionResult {
                ok: false,
                message: format!("Не удалось удалить {name} из реестра (код {del_rc})"),
            }
        }
    }
}

/// Returns the set of PIDs that currently own at least one visible taskbar window.
pub fn get_taskbar_pids() -> std::collections::HashSet<u32> {
    use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextLengthW,
        GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: isize) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            if !GetWindow(hwnd, GW_OWNER).is_null() {
                return 1;
            }
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_TOOLWINDOW) != 0 {
                return 1;
            }
            if GetWindowTextLengthW(hwnd) == 0 {
                return 1;
            }
            // Skip DWM-cloaked UWP/background windows (DWMWA_CLOAKED = 14)
            let mut cloaked: u32 = 0;
            let hr = DwmGetWindowAttribute(
                hwnd,
                14,
                &mut cloaked as *mut u32 as *mut _,
                std::mem::size_of::<u32>() as u32,
            );
            if hr == 0 && cloaked != 0 {
                return 1;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                let set = &mut *(lparam as *mut std::collections::HashSet<u32>);
                set.insert(pid);
            }
            1
        }
    }

    let mut pids = std::collections::HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), &mut pids as *mut _ as isize);
    }
    pids
}

/// Reads FileDescription from the executable's Win32 VERSIONINFO resource.
pub fn get_exe_friendly_name(exe_path: &str) -> Option<String> {
    #[link(name = "version")]
    unsafe extern "system" {
        fn GetFileVersionInfoSizeW(lptstrfilename: *const u16, lpdwhandle: *mut u32) -> u32;
        fn GetFileVersionInfoW(
            lptstrfilename: *const u16,
            dwhandle: u32,
            dwlen: u32,
            lpdata: *mut std::ffi::c_void,
        ) -> i32;
        fn VerQueryValueW(
            pblock: *const std::ffi::c_void,
            lpsubblock: *const u16,
            lplpbuffer: *mut *mut std::ffi::c_void,
            pulen: *mut u32,
        ) -> i32;
    }

    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() || !Path::new(clean).exists() {
        return None;
    }
    let wide = to_wide(clean);
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle);
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) == 0 {
            return None;
        }
        let trans_key = to_wide(r"\VarFileInfo\Translation");
        let mut trans_ptr: *mut std::ffi::c_void = null_mut();
        let mut trans_len = 0u32;
        let mut lang_cp = (0x0409u16, 0x04B0u16);
        if VerQueryValueW(
            buf.as_ptr() as *const _,
            trans_key.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        ) != 0
            && trans_len >= 4
            && !trans_ptr.is_null()
        {
            let vals = std::slice::from_raw_parts(trans_ptr as *const u16, 2);
            lang_cp = (vals[0], vals[1]);
        }

        let sub_keys = [
            format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", lang_cp.0, lang_cp.1),
            r"\StringFileInfo\040904b0\FileDescription".to_string(),
            r"\StringFileInfo\040904e4\FileDescription".to_string(),
            r"\StringFileInfo\041904b0\FileDescription".to_string(),
        ];
        for k in sub_keys {
            let wk = to_wide(&k);
            let mut val_ptr: *mut std::ffi::c_void = null_mut();
            let mut val_len = 0u32;
            if VerQueryValueW(
                buf.as_ptr() as *const _,
                wk.as_ptr(),
                &mut val_ptr,
                &mut val_len,
            ) != 0
                && val_len > 1
                && !val_ptr.is_null()
            {
                let s = from_wide_ptr(val_ptr as *const u16).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}
