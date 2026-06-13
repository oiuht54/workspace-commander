use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, FALSE, HANDLE, TRUE, SYSTEMTIME,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    FormatMessageW, FORMAT_MESSAGE_ALLOCATE_BUFFER, FORMAT_MESSAGE_FROM_SYSTEM,
    FORMAT_MESSAGE_IGNORE_INSERTS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JobObjectExtendedLimitInformation,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateProcessW, OpenEventW, ResumeThread, CREATE_SUSPENDED,
    PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};

pub fn to_wide_string(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub unsafe fn get_error_message(err_code: u32) -> String {
    let mut buf: *mut u16 = ptr::null_mut();
    let size = FormatMessageW(
        FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
        ptr::null(),
        err_code,
        0,
        &mut buf as *mut _ as *mut _,
        0,
        ptr::null_mut(),
    );

    if size == 0 || buf.is_null() {
        return format!("Win32 Error Code {}", err_code);
    }

    let slice = std::slice::from_raw_parts(buf, size as usize);
    let mut message = String::from_utf16_lossy(slice);
    message = message.trim().to_string();
    windows_sys::Win32::Foundation::LocalFree(buf as _);
    message
}

pub unsafe fn get_local_time_string() -> String {
    let mut st: SYSTEMTIME = std::mem::zeroed();
    GetLocalTime(&mut st);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub unsafe fn is_scenario_running(scenario_name: &str) -> bool {
    let event_name = format!("Local\\WorkspaceCommander_Stop_Event_{}", scenario_name);
    let event_name_wide = to_wide_string(&event_name);
    
    // Пытаемся открыть событие с правами синхронизации (легковесная проверка)
    const SYNCHRONIZE: u32 = 0x00100000;
    let h = OpenEventW(SYNCHRONIZE, FALSE, event_name_wide.as_ptr());
    if h != 0 {
        CloseHandle(h);
        true
    } else {
        false
    }
}

pub unsafe fn create_sync_objects(scenario_name: &str) -> Result<(HANDLE, HANDLE), String> {
    let event_name = format!("Local\\WorkspaceCommander_Stop_Event_{}", scenario_name);
    let event_name_wide = to_wide_string(&event_name);

    // Создаем Manual-Reset Event (второй параметр TRUE, чтобы событие оставалось активным пока его сбросят)
    let h_event = CreateEventW(ptr::null(), TRUE, FALSE, event_name_wide.as_ptr());
    if h_event == 0 {
        let err = GetLastError();
        return Err(format!("Failed to create stop event: {}", get_error_message(err)));
    }

    if GetLastError() == ERROR_ALREADY_EXISTS {
        CloseHandle(h_event);
        return Err(format!(
            "Scenario stop event for '{}' already exists in the namespace.",
            scenario_name
        ));
    }

    let job_name = format!("Local\\WorkspaceCommander_Job_{}", scenario_name);
    let job_name_wide = to_wide_string(&job_name);

    let h_job = CreateJobObjectW(ptr::null(), job_name_wide.as_ptr());
    if h_job == 0 {
        let err = GetLastError();
        CloseHandle(h_event);
        return Err(format!("Failed to create Job Object: {}", get_error_message(err)));
    }

    Ok((h_event, h_job))
}

pub unsafe fn configure_job_limits(job: HANDLE) -> Result<(), String> {
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

    let success = SetInformationJobObject(
        job,
        JobObjectExtendedLimitInformation,
        &info as *const _ as *const _,
        std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
    );

    if success == FALSE {
        let err = GetLastError();
        return Err(format!("Failed to configure Job Object: {}", get_error_message(err)));
    }

    Ok(())
}

pub unsafe fn spawn_in_job(
    job: HANDLE,
    path: &str,
    arguments: Option<&str>,
    working_dir: Option<&str>,
) -> Result<(), String> {
    let mut cmd_line_str = format!("\"{}\"", path);
    if let Some(args) = arguments {
        cmd_line_str.push(' ');
        cmd_line_str.push_str(args);
    }
    let mut cmd_line_wide = to_wide_string(&cmd_line_str);

    let working_dir_wide = working_dir.map(|d| to_wide_string(d));
    let lp_current_directory = working_dir_wide
        .as_ref()
        .map(|w| w.as_ptr())
        .unwrap_or(ptr::null());

    let mut si: STARTUPINFOW = std::mem::zeroed();
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = 5; // SW_SHOW (Показывать нормально)

    let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

    // Запускаем процесс в состоянии SUSPENDED, чтобы он не успел сбежать от Job Object
    let success = CreateProcessW(
        ptr::null(),
        cmd_line_wide.as_mut_ptr(),
        ptr::null(),
        ptr::null(),
        FALSE,
        CREATE_SUSPENDED,
        ptr::null(),
        lp_current_directory,
        &si,
        &mut pi,
    );

    if success == FALSE {
        let err = GetLastError();
        return Err(format!("CreateProcessW failed: {}", get_error_message(err)));
    }

    // Привязываем процесс к Job Object
    if AssignProcessToJobObject(job, pi.hProcess) == FALSE {
        let err = GetLastError();
        windows_sys::Win32::System::Threading::TerminateProcess(pi.hProcess, 1);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        return Err(format!("AssignProcessToJobObject failed: {}", get_error_message(err)));
    }

    // Возобновляем поток приложения
    if ResumeThread(pi.hThread) == u32::MAX {
        let err = GetLastError();
        windows_sys::Win32::System::Threading::TerminateProcess(pi.hProcess, 1);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        return Err(format!("ResumeThread failed: {}", get_error_message(err)));
    }

    // Закрываем дескрипторы за собой во избежание утечек
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);

    Ok(())
}

pub unsafe fn spawn_file(job: HANDLE, path: &str, args: Option<&str>) -> Result<(), String> {
    let path_buf = std::path::Path::new(path);
    if !path_buf.exists() && !path.starts_with("http://") && !path.starts_with("https://") {
        return Err(format!("Target path does not exist on disk: {}", path));
    }

    let ext = path_buf
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let auto_working_dir = path_buf.parent().and_then(|p| p.to_str());

    match ext.as_str() {
        "bat" | "cmd" => {
            let cmd_args = if let Some(a) = args {
                format!("/C \"\"{}\" {}\"", path, a)
            } else {
                format!("/C \"\"{}\"\"", path)
            };
            spawn_in_job(job, "C:\\Windows\\System32\\cmd.exe", Some(&cmd_args), auto_working_dir)
        }
        "lnk" => {
            if let Ok(shortcut) = lnk::ShellLink::open(path) {
                let target = shortcut.link_info()
                    .as_ref()
                    .and_then(|info| info.local_base_path().as_ref().map(|s| s.to_string()))
                    .unwrap_or_else(|| path.to_string());
                
                let target_args = shortcut.arguments().as_ref().cloned();
                
                let combined_args = match (target_args, args) {
                    (Some(sa), Some(ca)) => Some(format!("{} {}", sa, ca)),
                    (Some(sa), None) => Some(sa),
                    (None, Some(ca)) => Some(ca.to_string()),
                    (None, None) => None,
                };
                
                // Рекурсивный запуск по правильному типу файла
                spawn_file(job, &target, combined_args.as_deref())
            } else {
                Err(format!("Failed to parse Windows Shortcut (.lnk): {}", path))
            }
        }
        "exe" => {
            spawn_in_job(job, path, args, auto_working_dir)
        }
        _ => {
            // Если это документ, папка или веб-ссылка, открываем через explorer.exe
            let cmd_args = format!("\"{}\"", path);
            spawn_in_job(job, "C:\\Windows\\explorer.exe", Some(&cmd_args), auto_working_dir)
        }
    }
}

pub unsafe fn terminate_job(job: HANDLE) {
    TerminateJobObject(job, 0);
}

pub unsafe fn cleanup_handles(event: HANDLE, job: HANDLE) {
    CloseHandle(event);
    CloseHandle(job);
}