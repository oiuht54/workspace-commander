use serde::{Deserialize, Serialize};
use std::env;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppConfig {
    pub path: String,
    pub arguments: Option<String>,
    pub delay_seconds: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Scenario {
    pub name: String,
    pub apps: Vec<AppConfig>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Config {
    pub scenarios: Vec<Scenario>,
}

pub fn get_config_path() -> Result<PathBuf, String> {
    // 1. Сначала ищем файл scenarios.json в той же папке, где лежит сам EXE
    if let Ok(mut exe_path) = env::current_exe() {
        exe_path.set_file_name("scenarios.json");
        if exe_path.exists() {
            return Ok(exe_path);
        }
    }

    // 2. Если рядом с EXE нет, то смотрим в %APPDATA%/workspace-commander
    if let Some(appdata) = env::var_os("APPDATA") {
        let mut app_path = PathBuf::from(appdata);
        app_path.push("workspace-commander");
        app_path.push("scenarios.json");
        return Ok(app_path);
    }

    Err("Could not locate scenarios.json next to executable or in %APPDATA%".to_string())
}

pub fn load_config() -> Result<Config, String> {
    let path = get_config_path()?;
    if !path.exists() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let default_config = Config {
            scenarios: vec![
                Scenario {
                    name: "work".to_string(),
                    apps: vec![
                        AppConfig {
                            path: "C:\\Windows\\System32\\notepad.exe".to_string(),
                            arguments: None,
                            delay_seconds: Some(0),
                        },
                        AppConfig {
                            path: "C:\\Windows\\System32\\calc.exe".to_string(),
                            arguments: None,
                            delay_seconds: Some(2),
                        },
                    ],
                },
                Scenario {
                    name: "social".to_string(),
                    apps: vec![
                        AppConfig {
                            path: "C:\\Windows\\explorer.exe".to_string(),
                            arguments: Some("https://discord.com".to_string()),
                            delay_seconds: Some(0),
                        },
                    ],
                },
            ],
        };

        let data = serde_json::to_string_pretty(&default_config)
            .map_err(|e| format!("Failed to serialize default config: {}", e))?;
        std::fs::write(&path, data)
            .map_err(|e| format!("Failed to write default config to {:?}: {}", path, e))?;
        println!("Created a default config template at {:?}", path);
        return Ok(default_config);
    }

    let data = std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read config file: {}", e))?;
    let config: Config = serde_json::from_str(&data)
        .map_err(|e| format!("Failed to parse scenarios.json: {}", e))?;
    Ok(config)
}