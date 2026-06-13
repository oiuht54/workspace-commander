mod config;
mod win32;

fn print_usage() {
    println!("\x1b[1;36mWorkspace Commander v0.1.0\x1b[0m");
    println!("High-performance, zero-overhead GUI-less workspace manager using Windows Job Objects.");
    println!();
    println!("\x1b[1mUsage:\x1b[0m");
    println!("  workspace-commander.exe <command> [arguments]");
    println!();
    println!("\x1b[1mCommands:\x1b[0m");
    println!("  \x1b[32mrun <scenario_name>\x1b[0m   Launches specified scenario in the background.");
    println!("  \x1b[31mstop <scenario_name>\x1b[0m  Stops specified scenario and all its child processes.");
    println!("  \x1b[33mstop-all\x1b[0m              Stops all currently running scenarios.");
    println!("  \x1b[34mlist\x1b[0m                  Lists all configured scenarios and their current running state.");
    println!("  \x1b[35mhelp\x1b[0m                  Prints this help information.");
    println!();
    println!("\x1b[1mConfiguration:\x1b[0m");
    println!("  The configuration file 'scenarios.json' is located next to the executable");
    println!("  or falling back to '%APPDATA%/workspace-commander/scenarios.json'.");
    println!();
    println!("\x1b[1mWindows Integration Tip:\x1b[0m");
    println!("  Create a Desktop Shortcut with target: `path\\to\\workspace-commander.exe run work` to launch with 1-click.");
    println!("  Create another Shortcut with target: `path\\to\\workspace-commander.exe stop work` to terminate with 1-click.");
}

fn log_error(scenario: &str, msg: &str) {
    if let Ok(mut config_path) = config::get_config_path() {
        config_path.set_file_name("workspace-commander.log");
        let timestamp = unsafe { win32::get_local_time_string() };
        let log_line = format!("[{}] [Scenario: {}] ERROR: {}\n", timestamp, scenario, msg);
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(config_path)
            .and_then(|mut f| {
                use std::io::Write;
                f.write_all(log_line.as_bytes())
            });
    }
}

fn run_scenario(scenario_name: &str) {
    let config = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("\x1b[31mError loading configuration: {}\x1b[0m", e);
            std::process::exit(1);
        }
    };

    let exists = config
        .scenarios
        .iter()
        .any(|s| s.name.eq_ignore_ascii_case(scenario_name));

    if !exists {
        eprintln!(
            "\x1b[31mError: Scenario '{}' not found in configuration file.\x1b[0m",
            scenario_name
        );
        std::process::exit(1);
    }

    unsafe {
        if win32::is_scenario_running(scenario_name) {
            println!(
                "\x1b[33mWarning: Scenario '{}' is already running.\x1b[0m",
                scenario_name
            );
            std::process::exit(0);
        }
    }

    let current_exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("\x1b[31mError resolving current executable path: {}\x1b[0m", e);
            std::process::exit(1);
        }
    };

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    const DETACHED_PROCESS: u32 = 0x00000008;

    // Порождаем полностью отсоединенный невидимый фоновый процесс-демон
    let res = std::process::Command::new(current_exe)
        .arg("daemon")
        .arg(scenario_name)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn();

    match res {
        Ok(_) => {
            println!(
                "\x1b[32mSuccessfully launched scenario '{}' in the background.\x1b[0m",
                scenario_name
            );
        }
        Err(e) => {
            eprintln!("\x1b[31mError spawning background daemon: {}\x1b[0m", e);
            std::process::exit(1);
        }
    }
}

fn stop_scenario(scenario_name: &str) {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent};

        let event_name = format!("Local\\WorkspaceCommander_Stop_Event_{}", scenario_name);
        let event_name_wide = win32::to_wide_string(&event_name);

        const EVENT_MODIFY_STATE: u32 = 0x0002;
        let h_event = OpenEventW(EVENT_MODIFY_STATE, FALSE, event_name_wide.as_ptr());

        if h_event == 0 {
            eprintln!(
                "\x1b[31mError: Scenario '{}' is not running (or cannot be opened).\x1b[0m",
                scenario_name
            );
            std::process::exit(1);
        }

        const FALSE: i32 = 0;
        if SetEvent(h_event) == FALSE {
            let err = GetLastError();
            eprintln!(
                "\x1b[31mError: Failed to signal stop event: {}\x1b[0m",
                win32::get_error_message(err)
            );
            CloseHandle(h_event);
            std::process::exit(1);
        }

        CloseHandle(h_event);
        println!(
            "\x1b[32mSent stop signal to scenario '{}'. All processes inside the job will be terminated.\x1b[0m",
            scenario_name
        );
    }
}

fn stop_all() {
    let config = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("\x1b[31mError loading configuration: {}\x1b[0m", e);
            std::process::exit(1);
        }
    };

    let mut stopped_count = 0;

    for scenario in &config.scenarios {
        unsafe {
            if win32::is_scenario_running(&scenario.name) {
                use windows_sys::Win32::Foundation::CloseHandle;
                use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent};

                let event_name = format!("Local\\WorkspaceCommander_Stop_Event_{}", scenario.name);
                let event_name_wide = win32::to_wide_string(&event_name);
                const EVENT_MODIFY_STATE: u32 = 0x0002;
                let h_event = OpenEventW(EVENT_MODIFY_STATE, FALSE, event_name_wide.as_ptr());

                if h_event != 0 {
                    const FALSE: i32 = 0;
                    if SetEvent(h_event) != FALSE {
                        stopped_count += 1;
                        println!("\x1b[33mSignaled stop for scenario '{}'...\x1b[0m", scenario.name);
                    }
                    CloseHandle(h_event);
                }
            }
        }
    }

    if stopped_count == 0 {
        println!("No active running scenarios detected.");
    } else {
        println!(
            "\x1b[32mSuccessfully signaled stop to {} scenario(s).\x1b[0m",
            stopped_count
        );
    }
}

fn list_scenarios() {
    let config = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("\x1b[31mError loading configuration: {}\x1b[0m", e);
            std::process::exit(1);
        }
    };

    println!("\x1b[1;36m=====================================================");
    println!("        WORKSPACE COMMANDER CONFIGURATIONS           ");
    println!("=====================================================\x1b[0m");
    println!(
        "  \x1b[1m{:<18} {:<10} {:<15}\x1b[0m",
        "SCENARIO NAME", "APPS COUNT", "CURRENT STATUS"
    );
    println!(
        "  {:<18} {:<10} {:<15}",
        "-------------", "----------", "--------------"
    );

    for scenario in &config.scenarios {
        let running = unsafe { win32::is_scenario_running(&scenario.name) };
        let status_str = if running {
            "\x1b[1;32m[RUNNING] (Active)\x1b[0m"
        } else {
            "\x1b[90m[STOPPED]\x1b[0m"
        };
        println!(
            "  {:<18} {:<10} {}",
            scenario.name,
            scenario.apps.len(),
            status_str
        );
    }
    println!("\x1b[1;36m=====================================================\x1b[0m");
}

fn run_daemon(scenario_name: &str) {
    let config = match config::load_config() {
        Ok(c) => c,
        Err(e) => {
            log_error(scenario_name, &format!("Failed to load config: {}", e));
            std::process::exit(1);
        }
    };

    let scenario = match config
        .scenarios
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(scenario_name))
    {
        Some(s) => s,
        None => {
            log_error(scenario_name, "Scenario not found in config after daemon start.");
            std::process::exit(1);
        }
    };

    unsafe {
        let (h_event, h_job) = match win32::create_sync_objects(scenario_name) {
            Ok(handles) => handles,
            Err(e) => {
                log_error(scenario_name, &format!("Failed to init Win32 objects: {}", e));
                std::process::exit(1);
            }
        };

        if let Err(e) = win32::configure_job_limits(h_job) {
            log_error(scenario_name, &format!("Failed to configure Job limits: {}", e));
            win32::cleanup_handles(h_event, h_job);
            std::process::exit(1);
        }

        // Запуск приложений
        for app in &scenario.apps {
            let delay = app.delay_seconds.unwrap_or(0);
            if delay > 0 {
                use windows_sys::Win32::System::Threading::WaitForSingleObject;
                const WAIT_OBJECT_0: u32 = 0x00000000;
                
                // Ожидаем на событии с таймаутом! Прерываемое ожидание.
                let wait_res = WaitForSingleObject(h_event, (delay * 1000) as u32);
                if wait_res == WAIT_OBJECT_0 {
                    // Команда «Стоп» поступила во время задержки
                    win32::cleanup_handles(h_event, h_job);
                    std::process::exit(0);
                }
            }

            if let Err(e) = win32::spawn_file(h_job, &app.path, app.arguments.as_deref()) {
                log_error(
                    scenario_name,
                    &format!("Failed to launch App '{}': {}", app.path, e),
                );
            }
        }

        // Блокируем поток демона в вечном ожидании сигнала закрытия
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        const INFINITE: u32 = 0xFFFFFFFF;
        WaitForSingleObject(h_event, INFINITE);

        // Сигнал получен — ядро Windows завершает все процессы в Job
        win32::terminate_job(h_job);
        win32::cleanup_handles(h_event, h_job);
    }
}

const FALSE: i32 = 0;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_usage();
        return;
    }

    let command = args[1].to_lowercase();
    match command.as_str() {
        "run" => {
            if args.len() < 3 {
                eprintln!("\x1b[31mError: Scenario name is required.\x1b[0m");
                std::process::exit(1);
            }
            run_scenario(&args[2]);
        }
        "stop" => {
            if args.len() < 3 {
                eprintln!("\x1b[31mError: Scenario name is required.\x1b[0m");
                std::process::exit(1);
            }
            stop_scenario(&args[2]);
        }
        "stop-all" => {
            stop_all();
        }
        "list" => {
            list_scenarios();
        }
        "daemon" => {
            if args.len() < 3 {
                std::process::exit(1);
            }
            run_daemon(&args[2]);
        }
        "help" | "-h" | "--help" => {
            print_usage();
        }
        _ => {
            eprintln!("\x1b[31mError: Unknown command '{}'.\x1b[0m", command);
            print_usage();
            std::process::exit(1);
        }
    }
}