use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UPSTREAM_VERSION: &str = "v5.2";
const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const VK_MENU: u16 = 0x12;
const VK_O: u16 = 0x4f;
const VK_SHIFT: u16 = 0x10;

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyboardInput {
    virtual_key: u16,
    scan_code: u16,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
union InputData {
    keyboard: KeyboardInput,
    mouse: MouseInput,
}

#[repr(C)]
struct WindowsInput {
    input_type: u32,
    data: InputData,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
        parameter: isize,
    ) -> i32;
    fn GetWindowThreadProcessId(window: isize, process_id: *mut u32) -> u32;
    fn IsWindowVisible(window: isize) -> i32;
    fn IsIconic(window: isize) -> i32;
    fn ShowWindow(window: isize, command: i32) -> i32;
    fn SetForegroundWindow(window: isize) -> i32;
    fn GetForegroundWindow() -> isize;
    fn SendInput(count: u32, inputs: *const WindowsInput, size: i32) -> u32;
}

struct WindowSearch {
    process_id: u32,
    window: isize,
}

unsafe extern "system" fn find_process_window(window: isize, parameter: isize) -> i32 {
    let search = &mut *(parameter as *mut WindowSearch);
    let mut process_id = 0_u32;
    GetWindowThreadProcessId(window, &mut process_id);
    if process_id == search.process_id && IsWindowVisible(window) != 0 {
        search.window = window;
        return 0;
    }
    1
}

fn find_visible_window(process_id: u32) -> Option<isize> {
    let mut search = WindowSearch {
        process_id,
        window: 0,
    };
    unsafe {
        EnumWindows(
            Some(find_process_window),
            (&mut search as *mut WindowSearch) as isize,
        );
    }
    (search.window != 0).then_some(search.window)
}

fn keyboard_input(virtual_key: u16, flags: u32) -> WindowsInput {
    WindowsInput {
        input_type: INPUT_KEYBOARD,
        data: InputData {
            keyboard: KeyboardInput {
                virtual_key,
                scan_code: 0,
                flags,
                time: 0,
                extra_info: 0,
            },
        },
    }
}

fn send_scrcpy_display_shortcut(process_id: u32, turn_off: bool) -> Result<(), String> {
    let target = find_visible_window(process_id)
        .ok_or_else(|| "找不到当前 Scrcpy 窗口，无法实时切换手机屏幕".to_string())?;
    unsafe {
        if IsIconic(target) != 0 {
            ShowWindow(target, 9);
        }
        let previous = GetForegroundWindow();
        if SetForegroundWindow(target) == 0 {
            return Err("无法激活 Scrcpy 窗口以发送实时屏幕控制".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
        let mut inputs = Vec::with_capacity(6);
        inputs.push(keyboard_input(VK_MENU, 0));
        if !turn_off {
            inputs.push(keyboard_input(VK_SHIFT, 0));
        }
        inputs.push(keyboard_input(VK_O, 0));
        inputs.push(keyboard_input(VK_O, KEYEVENTF_KEYUP));
        if !turn_off {
            inputs.push(keyboard_input(VK_SHIFT, KEYEVENTF_KEYUP));
        }
        inputs.push(keyboard_input(VK_MENU, KEYEVENTF_KEYUP));
        let sent = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<WindowsInput>() as i32,
        );
        std::thread::sleep(std::time::Duration::from_millis(80));
        if previous != 0 && previous != target {
            SetForegroundWindow(previous);
        }
        if sent != inputs.len() as u32 {
            return Err("Windows 未能向 Scrcpy 发送显示电源快捷键".to_string());
        }
    }
    Ok(())
}
const UPSTREAM_COMMIT: &str = "ac19d5fc07d4fa6c14afd90c9f882952f7a5b59b";

#[derive(Clone)]
struct ManagerContext {
    root: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct TrustedNetwork {
    ssid: String,
    subnet: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    turn_screen_off: bool,
    stay_awake: bool,
    clipboard_sync: bool,
    audio: bool,
    max_size: u64,
    max_fps: u64,
    video_bit_rate: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsUpdate {
    stay_awake: bool,
    clipboard_sync: bool,
    audio: bool,
    max_size: u64,
    max_fps: u64,
    video_bit_rate: String,
}

#[derive(Clone, Debug)]
struct WorkflowConfig {
    device_serial: Option<String>,
    adb: String,
    scrcpy: String,
    scrcpy_args: Vec<String>,
    auto_connect: bool,
    trusted_networks: Vec<TrustedNetwork>,
}
fn discover_root() -> Result<PathBuf, String> {
    if let Ok(root) = env::var("SCRCPY_WORKFLOW_ROOT") {
        let path = PathBuf::from(root);
        if is_workflow_root(&path) {
            return Ok(path);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(current) = env::current_dir() {
        candidates.push(current);
    }
    if let Ok(executable) = env::current_exe() {
        if let Some(parent) = executable.parent() {
            candidates.push(parent.to_path_buf());
        }
    }

    for candidate in candidates {
        for ancestor in candidate.ancestors().take(12) {
            if is_workflow_root(ancestor) {
                return Ok(ancestor.to_path_buf());
            }
        }
    }

    Err(
        "找不到 scrcpy-workflow 根目录；请设置 SCRCPY_WORKFLOW_ROOT 或把管理程序放在项目根目录。"
            .to_string(),
    )
}

fn is_workflow_root(path: &Path) -> bool {
    path.join("config.ini").is_file() && path.join("scrcpy-supervisor.exe").is_file()
}

fn resolve_path(root: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

fn load_config(root: &Path) -> Result<WorkflowConfig, String> {
    let path = root.join("config.ini");
    let contents = fs::read_to_string(&path)
        .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    let mut values = HashMap::<String, String>::new();
    let mut trusted_networks = Vec::new();

    for raw_line in contents.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        if key == "trusted_network" {
            if let Some((ssid, subnet)) = value.split_once('|') {
                trusted_networks.push(TrustedNetwork {
                    ssid: ssid.trim().to_string(),
                    subnet: subnet.trim().to_string(),
                });
            }
        } else {
            values.insert(key, value);
        }
    }

    let adb = values
        .get("adb")
        .cloned()
        .unwrap_or_else(|| r"runtime\platform-tools\adb.exe".to_string());
    let scrcpy = values
        .get("scrcpy")
        .cloned()
        .unwrap_or_else(|| r"runtime\scrcpy-win64-v5.2\scrcpy.exe".to_string());
    let scrcpy_args = values
        .get("scrcpy_args")
        .map(|value| {
            value
                .split('|')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let auto_connect = matches!(
        values.get("auto_connect").map(String::as_str),
        Some("true" | "1" | "yes")
    );
    let device_serial = values
        .get("device_serial")
        .filter(|value| !value.is_empty())
        .cloned();

    Ok(WorkflowConfig {
        device_serial,
        adb,
        scrcpy,
        scrcpy_args,
        auto_connect,
        trusted_networks,
    })
}

fn settings_from_args(arguments: &[String]) -> Settings {
    let value_after = |prefix: &str| {
        arguments
            .iter()
            .find_map(|argument| argument.strip_prefix(prefix))
    };
    Settings {
        turn_screen_off: arguments.iter().any(|arg| arg == "--turn-screen-off"),
        stay_awake: arguments.iter().any(|arg| arg == "--stay-awake"),
        clipboard_sync: !arguments.iter().any(|arg| arg == "--no-clipboard-autosync"),
        audio: !arguments.iter().any(|arg| arg == "--no-audio"),
        max_size: value_after("--max-size=")
            .and_then(|value| value.parse().ok())
            .unwrap_or(1080),
        max_fps: value_after("--max-fps=")
            .and_then(|value| value.parse().ok())
            .unwrap_or(60),
        video_bit_rate: value_after("--video-bit-rate=").unwrap_or("4M").to_string(),
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn read_supervisor_status(root: &Path) -> Value {
    let path = root.join("state").join("supervisor-status.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str::<Value>(&contents).ok())
        .unwrap_or_else(|| json!({}))
}

fn supervisor_is_running(status: &Value) -> bool {
    let updated = status
        .get("updated_at")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    now_epoch().saturating_sub(updated) <= 8
}

fn ensure_supervisor(root: &Path) -> Result<bool, String> {
    let status = read_supervisor_status(root);
    if supervisor_is_running(&status) {
        return Ok(false);
    }
    let executable = root.join("scrcpy-supervisor.exe");
    if !executable.is_file() {
        return Err(format!("缺少 {}", executable.display()));
    }
    Command::new(&executable)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("无法启动守护程序：{error}"))?;
    Ok(true)
}

fn adb_output(root: &Path, config: &WorkflowConfig, arguments: &[&str]) -> Result<String, String> {
    let adb = resolve_path(root, &config.adb);
    let output = Command::new(&adb)
        .args(arguments)
        .current_dir(root)
        .env("ADB", &adb)
        .env("ADB_MDNS_OPENSCREEN", "0")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法运行 ADB：{error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn authorized_adb_serials(root: &Path, config: &WorkflowConfig) -> Vec<String> {
    let output = adb_output(root, config, &["devices"]).unwrap_or_default();
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            if fields.next()? == "device" {
                Some(serial.to_string())
            } else {
                None
            }
        })
        .collect()
}

fn section<'a>(text: &'a str, start: &str, end: Option<&str>) -> &'a str {
    let Some(start_index) = text.find(start) else {
        return "";
    };
    let body = &text[start_index + start.len()..];
    let body = body
        .strip_prefix('\n')
        .unwrap_or(body)
        .strip_prefix('\r')
        .unwrap_or(body);
    if let Some(end_marker) = end {
        body.split(end_marker).next().unwrap_or("").trim()
    } else {
        body.trim()
    }
}

fn parse_ssid(wifi: &str) -> Option<String> {
    let line = wifi.lines().find(|line| line.contains("WifiInfo: SSID:"))?;
    let start = line.find("SSID: \"")? + "SSID: \"".len();
    let remainder = &line[start..];
    let end = remainder.find('"')?;
    Some(remainder[..end].to_string())
}

fn parse_ip(wifi: &str) -> Option<String> {
    let line = wifi.lines().find(|line| line.contains("IP: /"))?;
    let start = line.find("IP: /")? + "IP: /".len();
    let remainder = &line[start..];
    let end = remainder.find(',').unwrap_or(remainder.len());
    Some(remainder[..end].trim().to_string())
}

fn parse_battery(battery: &str) -> Option<u64> {
    battery.lines().find_map(|line| {
        line.trim()
            .strip_prefix("level:")
            .and_then(|value| value.trim().parse().ok())
    })
}

fn parse_wlan_subnet(route: &str) -> Option<String> {
    route
        .lines()
        .find(|line| line.split_whitespace().any(|token| token.contains("wlan")))
        .and_then(|line| line.split_whitespace().next())
        .filter(|token| token.contains('/') && token.contains('.'))
        .map(str::to_string)
}
fn parse_display_power_off(surface_flinger: &str) -> Option<bool> {
    surface_flinger.lines().find_map(|line| {
        let value = line.trim().strip_prefix("powerMode=")?;
        let normalized = value.trim().to_ascii_lowercase();
        Some(matches!(
            normalized.as_str(),
            "off" | "doze" | "dozesuspend" | "doze_suspend"
        ))
    })
}

fn query_display_power_off(
    root: &Path,
    config: &WorkflowConfig,
    adb_serial: &str,
) -> Result<bool, String> {
    let output = adb_output(
        root,
        config,
        &[
            "-s",
            adb_serial,
            "shell",
            "dumpsys",
            "SurfaceFlinger",
            "--displays",
        ],
    )?;
    parse_display_power_off(&output)
        .ok_or_else(|| "手机没有返回 SurfaceFlinger powerMode 状态".to_string())
}
fn probe_phone(root: &Path, config: &WorkflowConfig, adb_serial: &str) -> Value {
    let script = "echo __SCRCPY_HARDWARE__; getprop ro.serialno; echo __SCRCPY_MANUFACTURER__; getprop ro.product.manufacturer; echo __SCRCPY_MODEL__; getprop ro.product.model; echo __SCRCPY_ANDROID__; getprop ro.build.version.release; echo __SCRCPY_BATTERY__; dumpsys battery; echo __SCRCPY_WIFI__; cmd wifi status; echo __SCRCPY_ROUTE__; ip route; echo __SCRCPY_DISPLAY_POWER__; dumpsys SurfaceFlinger --displays";
    let output = adb_output(root, config, &["-s", adb_serial, "shell", script]).unwrap_or_default();
    let hardware_serial = section(
        &output,
        "__SCRCPY_HARDWARE__",
        Some("__SCRCPY_MANUFACTURER__"),
    )
    .trim()
    .to_string();
    let manufacturer = section(&output, "__SCRCPY_MANUFACTURER__", Some("__SCRCPY_MODEL__"))
        .trim()
        .to_string();
    let model = section(&output, "__SCRCPY_MODEL__", Some("__SCRCPY_ANDROID__"))
        .trim()
        .to_string();
    let android = section(&output, "__SCRCPY_ANDROID__", Some("__SCRCPY_BATTERY__"))
        .trim()
        .to_string();
    let battery_text = section(&output, "__SCRCPY_BATTERY__", Some("__SCRCPY_WIFI__"));
    let wifi = section(&output, "__SCRCPY_WIFI__", Some("__SCRCPY_ROUTE__"));
    let route = section(
        &output,
        "__SCRCPY_ROUTE__",
        Some("__SCRCPY_DISPLAY_POWER__"),
    );
    let display_power = section(&output, "__SCRCPY_DISPLAY_POWER__", None);
    let screen_off = parse_display_power_off(display_power);
    let ssid = parse_ssid(wifi);
    let ip = parse_ip(wifi);
    let subnet = parse_wlan_subnet(route);
    let trusted = match (&ssid, &subnet) {
        (Some(ssid), Some(subnet)) => config
            .trusted_networks
            .iter()
            .any(|network| network.ssid == *ssid && network.subnet == *subnet),
        _ => false,
    };

    json!({
        "adbSerial": adb_serial,
        "hardwareSerial": hardware_serial,
        "manufacturer": manufacturer,
        "model": model,
        "android": android,
        "battery": parse_battery(battery_text),
        "wifiSsid": ssid,
        "wifiIp": ip,
        "subnet": subnet,
        "networkTrusted": trusted,
        "screenOff": screen_off,
        "bound": config.device_serial.as_deref() == Some(hardware_serial.as_str())
    })
}

fn tail_lines(path: &Path, limit: usize) -> Vec<String> {
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = contents.lines().map(str::to_string).collect();
    if lines.len() > limit {
        lines = lines.split_off(lines.len() - limit);
    }
    lines
}

fn build_status(root: &Path, started_supervisor: bool) -> Result<Value, String> {
    let config = load_config(root)?;
    let settings = settings_from_args(&config.scrcpy_args);
    let mut supervisor = read_supervisor_status(root);
    let running = supervisor_is_running(&supervisor);
    if !supervisor.is_object() {
        supervisor = json!({});
    }
    let serials = authorized_adb_serials(root, &config);
    let preferred = supervisor
        .get("adb_serial")
        .and_then(Value::as_str)
        .filter(|serial| serials.iter().any(|candidate| candidate == serial))
        .map(str::to_string)
        .or_else(|| {
            if serials.len() == 1 {
                Some(serials[0].clone())
            } else {
                None
            }
        });
    let phone = preferred
        .as_deref()
        .map(|serial| probe_phone(root, &config, serial));

    let adb_path = resolve_path(root, &config.adb);
    let scrcpy_path = resolve_path(root, &config.scrcpy);
    let supervisor_exe = root.join("scrcpy-supervisor.exe");

    Ok(json!({
        "generatedAt": now_epoch(),
        "root": root.to_string_lossy(),
        "supervisor": {
            "running": running,
            "startedByManager": started_supervisor,
            "status": supervisor,
            "executable": supervisor_exe.to_string_lossy()
        },
        "config": {
            "deviceSerial": config.device_serial,
            "autoConnect": config.auto_connect,
            "adbPath": adb_path.to_string_lossy(),
            "scrcpyPath": scrcpy_path.to_string_lossy(),
            "scrcpyArgs": config.scrcpy_args,
            "trustedNetworks": config.trusted_networks
        },
        "settings": settings,
        "phone": phone,
        "authorizedAdbSerials": serials,
        "core": {
            "name": "Scrcpy",
            "version": UPSTREAM_VERSION,
            "upstreamCommit": UPSTREAM_COMMIT,
            "sourcePath": "vendor/scrcpy",
            "upstreamUrl": "https://github.com/Genymobile/scrcpy"
        }
    }))
}

fn rewrite_config(root: &Path, updates: &[(&str, Vec<String>)]) -> Result<(), String> {
    let path = root.join("config.ini");
    let contents = fs::read_to_string(&path)
        .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    let mut lines: Vec<String> = contents.lines().map(str::to_string).collect();

    for (key, values) in updates {
        let prefix = format!("{key}=");
        lines.retain(|line| !line.trim_start().starts_with(&prefix));
        for value in values {
            lines.push(format!("{key}={value}"));
        }
    }

    let temporary = root.join("config.ini.tmp");
    let output = lines.join("\r\n") + "\r\n";
    fs::write(&temporary, output).map_err(|error| format!("无法写入临时配置：{error}"))?;
    let _ = fs::remove_file(&path);
    fs::rename(&temporary, &path).map_err(|error| format!("无法替换 config.ini：{error}"))?;
    Ok(())
}

fn write_control(root: &Path, command: &str) -> Result<(), String> {
    let state_dir = root.join("state");
    fs::create_dir_all(&state_dir).map_err(|error| format!("无法创建状态目录：{error}"))?;
    let temporary = state_dir.join("command.txt.tmp");
    let destination = state_dir.join("command.txt");
    fs::write(&temporary, format!("{command}\n"))
        .map_err(|error| format!("无法写入控制命令：{error}"))?;
    let _ = fs::remove_file(&destination);
    fs::rename(&temporary, destination).map_err(|error| format!("无法提交控制命令：{error}"))
}

fn set_trusted_networks(root: &Path, networks: &[TrustedNetwork]) -> Result<(), String> {
    let values = networks
        .iter()
        .map(|network| format!("{}|{}", network.ssid, network.subnet))
        .collect();
    rewrite_config(root, &[("trusted_network", values)])
}

#[tauri::command]
fn get_status(context: State<'_, ManagerContext>) -> Result<Value, String> {
    if !is_workflow_root(&context.root) {
        return Err(format!(
            "{} 不是有效的 scrcpy-workflow 根目录",
            context.root.display()
        ));
    }
    let started = ensure_supervisor(&context.root)?;
    if started {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    build_status(&context.root, started)
}

#[tauri::command]
fn update_settings(
    context: State<'_, ManagerContext>,
    settings: SettingsUpdate,
) -> Result<Value, String> {
    if !(480..=2400).contains(&settings.max_size) {
        return Err("分辨率必须在 480–2400 之间".to_string());
    }
    if !(30..=120).contains(&settings.max_fps) {
        return Err("帧率必须在 30–120 之间".to_string());
    }
    let current_config = load_config(&context.root)?;
    let supervisor_status = read_supervisor_status(&context.root);
    let actual_screen_off = supervisor_status
        .get("adb_serial")
        .and_then(Value::as_str)
        .and_then(|serial| query_display_power_off(&context.root, &current_config, serial).ok());
    let screen_off = actual_screen_off.unwrap_or_else(|| {
        current_config
            .scrcpy_args
            .iter()
            .any(|argument| argument == "--turn-screen-off")
    });

    let numeric_bitrate = settings
        .video_bit_rate
        .strip_suffix('M')
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| (1..=20).contains(value))
        .ok_or_else(|| "码率必须是 1M–20M".to_string())?;

    let mut arguments = vec![
        format!("--max-size={}", settings.max_size),
        format!("--max-fps={}", settings.max_fps),
        format!("--video-bit-rate={numeric_bitrate}M"),
    ];
    if !settings.clipboard_sync {
        arguments.push("--no-clipboard-autosync".to_string());
    }
    if !settings.audio {
        arguments.push("--no-audio".to_string());
    }
    if screen_off {
        arguments.push("--turn-screen-off".to_string());
    }
    if settings.stay_awake {
        arguments.push("--stay-awake".to_string());
    }
    arguments.push("--shortcut-mod=lalt".to_string());

    rewrite_config(&context.root, &[("scrcpy_args", vec![arguments.join("|")])])?;
    write_control(&context.root, "restart")?;
    Ok(build_status(&context.root, false)?)
}

#[tauri::command]
fn set_connection_enabled(
    context: State<'_, ManagerContext>,
    enabled: bool,
) -> Result<Value, String> {
    rewrite_config(
        &context.root,
        &[("auto_connect", vec![enabled.to_string()])],
    )?;
    if enabled {
        ensure_supervisor(&context.root)?;
        write_control(&context.root, "connect")?;
    } else {
        write_control(&context.root, "disconnect")?;
    }
    std::thread::sleep(std::time::Duration::from_millis(450));
    build_status(&context.root, false)
}
#[tauri::command]
fn toggle_screen(context: State<'_, ManagerContext>) -> Result<Value, String> {
    let supervisor_status = read_supervisor_status(&context.root);
    let process_id = supervisor_status
        .get("scrcpy_pid")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| "Scrcpy 尚未运行，无法实时切换手机屏幕".to_string())?;
    let adb_serial = supervisor_status
        .get("adb_serial")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "当前没有可查询显示状态的已绑定手机".to_string())?;
    let config = load_config(&context.root)?;
    let currently_off = query_display_power_off(&context.root, &config, adb_serial)?;
    let desired_off = !currently_off;

    send_scrcpy_display_shortcut(process_id, desired_off)?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1800);
    let mut confirmed = false;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if query_display_power_off(&context.root, &config, adb_serial)? == desired_off {
            confirmed = true;
            break;
        }
    }
    if !confirmed {
        return Err(format!(
            "已向 Scrcpy 发送显示电源切换，但手机 powerMode 未同步为 {}",
            if desired_off { "Off" } else { "Normal" }
        ));
    }

    let mut arguments = config.scrcpy_args;
    arguments.retain(|argument| {
        argument != "--turn-screen-off" && !argument.starts_with("--shortcut-mod=")
    });
    if desired_off {
        arguments.push("--turn-screen-off".to_string());
    }
    arguments.push("--shortcut-mod=lalt".to_string());
    rewrite_config(&context.root, &[("scrcpy_args", vec![arguments.join("|")])])?;
    Ok(build_status(&context.root, false)?)
}
#[tauri::command]
fn trust_current_network(context: State<'_, ManagerContext>) -> Result<Value, String> {
    let status = read_supervisor_status(&context.root);
    let ssid = status
        .get("ssid")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "当前没有可信任的已连接手机网络".to_string())?
        .to_string();
    let subnet = status
        .get("subnet")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "无法获取当前手机网络子网".to_string())?
        .to_string();
    let config = load_config(&context.root)?;
    let mut networks = config.trusted_networks;
    if !networks
        .iter()
        .any(|network| network.ssid == ssid && network.subnet == subnet)
    {
        networks.push(TrustedNetwork { ssid, subnet });
        set_trusted_networks(&context.root, &networks)?;
        write_control(&context.root, "restart")?;
    }
    build_status(&context.root, false)
}

#[tauri::command]
fn remove_trusted_network(
    context: State<'_, ManagerContext>,
    ssid: String,
    subnet: String,
) -> Result<Value, String> {
    let config = load_config(&context.root)?;
    let networks: Vec<TrustedNetwork> = config
        .trusted_networks
        .into_iter()
        .filter(|network| !(network.ssid == ssid && network.subnet == subnet))
        .collect();
    set_trusted_networks(&context.root, &networks)?;
    write_control(&context.root, "restart")?;
    build_status(&context.root, false)
}

#[tauri::command]
fn bind_current_phone(context: State<'_, ManagerContext>) -> Result<Value, String> {
    let config = load_config(&context.root)?;
    let status = read_supervisor_status(&context.root);
    let serial = status
        .get("adb_serial")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            authorized_adb_serials(&context.root, &config)
                .into_iter()
                .next()
        })
        .ok_or_else(|| "当前没有已授权的手机".to_string())?;
    let hardware = adb_output(
        &context.root,
        &config,
        &["-s", &serial, "shell", "getprop", "ro.serialno"],
    )?
    .trim()
    .to_string();
    if hardware.is_empty() {
        return Err("无法读取手机硬件序列号".to_string());
    }
    rewrite_config(&context.root, &[("device_serial", vec![hardware])])?;
    write_control(&context.root, "restart")?;
    build_status(&context.root, false)
}

#[tauri::command]
fn unbind_phone(context: State<'_, ManagerContext>) -> Result<Value, String> {
    rewrite_config(&context.root, &[("device_serial", vec![String::new()])])?;
    write_control(&context.root, "restart")?;
    build_status(&context.root, false)
}

#[tauri::command]
fn supervisor_action(context: State<'_, ManagerContext>, action: String) -> Result<Value, String> {
    let normalized = action.to_ascii_lowercase();
    if !matches!(
        normalized.as_str(),
        "restart" | "pause" | "resume" | "reconnect" | "disconnect"
    ) {
        return Err(format!("不支持的管理命令：{action}"));
    }
    if matches!(normalized.as_str(), "resume" | "reconnect" | "restart") {
        ensure_supervisor(&context.root)?;
    }
    write_control(&context.root, &normalized)?;
    std::thread::sleep(std::time::Duration::from_millis(350));
    build_status(&context.root, false)
}

#[tauri::command]
fn get_logs(context: State<'_, ManagerContext>, lines: Option<usize>) -> Vec<String> {
    let limit = lines.unwrap_or(80).clamp(1, 200);
    tail_lines(&context.root.join("state").join("supervisor.log"), limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> WorkflowConfig {
        WorkflowConfig {
            device_serial: Some("device-1".to_string()),
            adb: "adb.exe".to_string(),
            scrcpy: "scrcpy.exe".to_string(),
            auto_connect: false,
            scrcpy_args: vec![
                "--no-clipboard-autosync".to_string(),
                "--no-audio".to_string(),
                "--max-size=1080".to_string(),
                "--max-fps=60".to_string(),
                "--video-bit-rate=4M".to_string(),
                "--turn-screen-off".to_string(),
                "--stay-awake".to_string(),
            ],
            trusted_networks: vec![TrustedNetwork {
                ssid: "Home".to_string(),
                subnet: "192.168.1.0/24".to_string(),
            }],
        }
    }

    #[test]
    fn parses_scrcpy_settings() {
        let settings = settings_from_args(&sample_config().scrcpy_args);
        assert!(!settings.clipboard_sync);
        assert!(!settings.audio);
        assert!(settings.turn_screen_off);
        assert!(settings.stay_awake);
        assert_eq!(settings.max_size, 1080);
        assert_eq!(settings.max_fps, 60);
        assert_eq!(settings.video_bit_rate, "4M");
    }

    #[test]
    fn parses_android_wifi_probe() {
        let wifi =
            r#"WifiInfo: SSID: "HUAWEI-TEST", BSSID: aa:bb:cc, IP: /192.0.2.70, Security type: 2"#;
        assert_eq!(parse_ssid(wifi).as_deref(), Some("HUAWEI-TEST"));
        assert_eq!(parse_ip(wifi).as_deref(), Some("192.0.2.70"));
        let battery = "  AC powered: false\n  level: 78\n  status: 3";
        assert_eq!(parse_battery(battery), Some(78));
        let route = "198.51.100.24/30 dev tun0 proto kernel scope link src 198.51.100.25\n192.0.2.0/24 dev wlan0 proto kernel scope link src 192.0.2.70";
        assert_eq!(parse_wlan_subnet(route).as_deref(), Some("192.0.2.0/24"));
    }

    #[test]
    fn extracts_adb_shell_sections() {
        let output = "__A__\nvalue-a\r\n__B__\nvalue-b\r\n__C__\nvalue-c\r\n";
        assert_eq!(section(output, "__A__", Some("__B__")).trim(), "value-a");
        assert_eq!(section(output, "__B__", Some("__C__")).trim(), "value-b");
        assert_eq!(section(output, "__C__", None).trim(), "value-c");
    }

    #[test]
    fn parses_surfaceflinger_display_power_modes() {
        assert_eq!(
            parse_display_power_off("Display 1\npowerMode=Off\n"),
            Some(true)
        );
        assert_eq!(
            parse_display_power_off("Display 1\npowerMode=Normal\n"),
            Some(false)
        );
        assert_eq!(
            parse_display_power_off("Display 1\npowerMode=Doze\n"),
            Some(true)
        );
        assert_eq!(parse_display_power_off("Display 1\n"), None);
    }
    #[test]
    fn rewrites_and_reloads_trusted_networks() {
        let root = env::temp_dir().join(format!("scrcpy-manager-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("config.ini"),
            "device_serial=abc\r\ntrusted_network=Old|10.0.0.0/24\r\n",
        )
        .unwrap();

        set_trusted_networks(
            &root,
            &[
                TrustedNetwork {
                    ssid: "Home".to_string(),
                    subnet: "192.168.1.0/24".to_string(),
                },
                TrustedNetwork {
                    ssid: "Work".to_string(),
                    subnet: "10.1.0.0/24".to_string(),
                },
            ],
        )
        .unwrap();
        let loaded = load_config(&root).unwrap();
        assert_eq!(loaded.trusted_networks.len(), 2);
        assert_eq!(loaded.trusted_networks[0].ssid, "Home");
        assert_eq!(loaded.device_serial.as_deref(), Some("abc"));
        let _ = fs::remove_dir_all(&root);
    }
}
#[tauri::command]
fn window_minimize(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|error| error.to_string())
}

#[tauri::command]
fn window_toggle_maximize(window: tauri::WebviewWindow) -> Result<(), String> {
    let maximized = window.is_maximized().map_err(|error| error.to_string())?;
    if maximized {
        window.unmaximize().map_err(|error| error.to_string())
    } else {
        window.maximize().map_err(|error| error.to_string())
    }
}

#[tauri::command]
fn window_close(window: tauri::WebviewWindow) -> Result<(), String> {
    window.close().map_err(|error| error.to_string())
}
pub fn run() {
    let root = discover_root()
        .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    tauri::Builder::default()
        .manage(ManagerContext { root })
        .invoke_handler(tauri::generate_handler![
            get_status,
            update_settings,
            set_connection_enabled,
            toggle_screen,
            trust_current_network,
            remove_trusted_network,
            bind_current_phone,
            unbind_phone,
            supervisor_action,
            get_logs,
            window_minimize,
            window_toggle_maximize,
            window_close
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Scrcpy Manager");
}
