#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const LOG_LIMIT_BYTES: u64 = 1_048_576;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *mut std::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

fn acquire_single_instance() -> Option<*mut std::ffi::c_void> {
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let name: Vec<u16> = "Local\\ScrcpyWorkflowSupervisor\0".encode_utf16().collect();
    unsafe {
        SetLastError(0);
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

#[derive(Clone)]
struct Config {
    base_dir: PathBuf,
    device_serial: Option<String>,
    adb_path: PathBuf,
    scrcpy_path: PathBuf,
    scrcpy_args: Vec<String>,
    auto_connect: bool,
    trusted_networks: Vec<(String, String)>,
    poll_interval: Duration,
    restart_delay: Duration,
}

impl Config {
    fn load(base_dir: PathBuf) -> Result<Self, String> {
        let config_path = base_dir.join("config.ini");
        let contents = fs::read_to_string(&config_path)
            .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;

        let mut values = Vec::new();
        for raw_line in contents.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("invalid config line: {line}"));
            };
            values.push((key.trim().to_ascii_lowercase(), value.trim().to_string()));
        }

        let get = |key: &str| {
            values
                .iter()
                .rev()
                .find(|(candidate, _)| candidate == key)
                .map(|(_, value)| value.clone())
        };

        let trusted_networks = values
            .iter()
            .filter(|(key, _)| key == "trusted_network")
            .filter_map(|(_, value)| value.split_once('|'))
            .map(|(ssid, subnet)| (ssid.trim().to_string(), subnet.trim().to_string()))
            .filter(|(ssid, subnet)| !ssid.is_empty() && !subnet.is_empty())
            .collect();

        let adb = get("adb").unwrap_or_else(|| r"runtime\platform-tools\adb.exe".to_string());
        let scrcpy =
            get("scrcpy").unwrap_or_else(|| r"runtime\scrcpy-win64-v5.2\scrcpy.exe".to_string());
        let scrcpy_args = get("scrcpy_args")
            .unwrap_or_else(|| {
                "--no-clipboard-autosync|--no-audio|--max-size=1080|--max-fps=60|--video-bit-rate=4M|--shortcut-mod=lalt"
                    .to_string()
            })
            .split('|')
            .map(str::trim)
            .filter(|argument| !argument.is_empty())
            .map(str::to_string)
            .collect();

        let auto_connect = matches!(get("auto_connect").as_deref(), Some("true" | "1" | "yes"));

        let poll_ms = parse_u64(get("poll_ms").as_deref(), 1500, 250, 60_000)?;
        let restart_delay_ms = parse_u64(get("restart_delay_ms").as_deref(), 3000, 500, 120_000)?;

        let device_serial = get("device_serial")
            .filter(|serial| !serial.is_empty())
            .map(|serial| serial.trim().to_string());

        Ok(Self {
            adb_path: resolve_path(&base_dir, &adb),
            scrcpy_path: resolve_path(&base_dir, &scrcpy),
            scrcpy_args,
            auto_connect,
            trusted_networks,
            device_serial,
            poll_interval: Duration::from_millis(poll_ms),
            restart_delay: Duration::from_millis(restart_delay_ms),
            base_dir,
        })
    }
}

fn parse_u64(value: Option<&str>, default: u64, minimum: u64, maximum: u64) -> Result<u64, String> {
    let value = match value {
        Some(value) if !value.is_empty() => value
            .parse::<u64>()
            .map_err(|_| format!("invalid numeric config value: {value}"))?,
        _ => default,
    };

    if !(minimum..=maximum).contains(&value) {
        return Err(format!(
            "numeric config value {value} is outside {minimum}..={maximum}"
        ));
    }
    Ok(value)
}

fn resolve_path(base_dir: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        base_dir.join(path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    serial: String,
    state: String,
}

fn adb_command(config: &Config, arguments: &[&str]) -> Command {
    let mut command = Command::new(&config.adb_path);
    command
        .args(arguments)
        .current_dir(&config.base_dir)
        .env("ADB", &config.adb_path)
        .env("ADB_MDNS_OPENSCREEN", "0")
        .creation_flags(CREATE_NO_WINDOW);
    command
}

fn run_adb(config: &Config, arguments: &[&str]) -> Result<String, String> {
    let output = adb_command(config, arguments)
        .output()
        .map_err(|error| format!("failed to run adb {}: {error}", arguments.join(" ")))?;

    if !output.status.success() {
        return Err(format!(
            "adb {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn list_devices(config: &Config) -> Result<Vec<Device>, String> {
    let output = run_adb(config, &["devices"])?;
    let devices = output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
                return None;
            }

            let mut fields = line.split_whitespace();
            let serial = fields.next()?.to_string();
            let state = fields.next()?.to_string();
            Some(Device { serial, state })
        })
        .collect();

    Ok(devices)
}

struct Log {
    path: PathBuf,
}

impl Log {
    fn initialize(base_dir: &Path) -> Result<Self, String> {
        let state_dir = base_dir.join("state");
        fs::create_dir_all(&state_dir)
            .map_err(|error| format!("cannot create {}: {error}", state_dir.display()))?;
        let path = state_dir.join("supervisor.log");

        if fs::metadata(&path)
            .map(|metadata| metadata.len() > LOG_LIMIT_BYTES)
            .unwrap_or(false)
        {
            let old_path = state_dir.join("supervisor.old.log");
            if old_path.exists() {
                fs::remove_file(&old_path)
                    .map_err(|error| format!("cannot rotate {}: {error}", old_path.display()))?;
            }
            fs::rename(&path, &old_path)
                .map_err(|error| format!("cannot rotate {}: {error}", path.display()))?;
        }

        Ok(Self { path })
    }

    fn write(&self, message: &str) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default();

        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(file, "[{timestamp}] {message}");
        }
    }
}

fn select_target(
    config: &Config,
    devices: &[Device],
    hardware_cache: &mut Vec<(String, String)>,
) -> Option<String> {
    if let Some(configured) = &config.device_serial {
        for device in devices
            .iter()
            .filter(|candidate| candidate.state == "device")
        {
            if device_matches(device, configured) {
                return Some(device.serial.clone());
            }

            let hardware = if let Some((_, value)) = hardware_cache
                .iter()
                .find(|(serial, _)| serial == &device.serial)
            {
                Some(value.clone())
            } else {
                let detected = hardware_serial(config, &device.serial);
                if let Some(value) = &detected {
                    hardware_cache.push((device.serial.clone(), value.clone()));
                }
                detected
            };

            if hardware.as_deref() == Some(configured.as_str()) {
                return Some(device.serial.clone());
            }
        }
        return None;
    }

    let authorized: Vec<&Device> = devices
        .iter()
        .filter(|device| device.state == "device")
        .collect();
    if authorized.len() == 1 {
        Some(authorized[0].serial.clone())
    } else {
        None
    }
}

fn hardware_serial(config: &Config, adb_serial: &str) -> Option<String> {
    let output = run_adb(
        config,
        &["-s", adb_serial, "shell", "getprop", "ro.serialno"],
    )
    .ok()?;
    let value = output.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn mdns_connect_endpoint(config: &Config) -> Result<Option<String>, String> {
    let output = run_adb(config, &["mdns", "services"])?;
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 3 && fields[1] == "_adb-tls-connect._tcp" && fields[2].contains(':') {
            return Ok(Some(fields[2].to_string()));
        }
    }
    Ok(None)
}

fn device_matches(device: &Device, configured: &str) -> bool {
    device.serial == configured || device.serial.starts_with(&format!("adb-{configured}-"))
}
fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            character if character < ' ' => {
                escaped.push_str(&format!("\\u{:04x}", character as u32))
            }
            character => escaped.push(character),
        }
    }
    escaped
}

fn json_string(value: Option<&str>) -> String {
    value
        .map(|value| format!("\"{}\"", json_escape(value)))
        .unwrap_or_else(|| "null".to_string())
}

fn read_control_command(base_dir: &Path) -> Option<String> {
    let path = base_dir.join("state").join("command.txt");
    let contents = fs::read_to_string(path).ok()?;
    let _ = fs::remove_file(base_dir.join("state").join("command.txt"));
    let command = contents.lines().next()?.trim().to_ascii_lowercase();
    if command.is_empty() {
        None
    } else {
        Some(command)
    }
}

fn write_status_file(
    base_dir: &Path,
    adb_connected: bool,
    adb_serial: Option<&str>,
    scrcpy_pid: Option<u32>,
    paused: bool,
    network_trusted: bool,
    ssid: Option<&str>,
    subnet: Option<&str>,
    note: &str,
) {
    let state_dir = base_dir.join("state");
    if fs::create_dir_all(&state_dir).is_err() {
        return;
    }
    let updated_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let status = format!(
        "{{\"updated_at\":{updated_at},\"supervisor_pid\":{},\"adb_connected\":{adb_connected},\"adb_serial\":{},\"scrcpy_pid\":{},\"paused\":{paused},\"network_trusted\":{network_trusted},\"ssid\":{},\"subnet\":{},\"note\":\"{}\"}}\n",
        std::process::id(),
        json_string(adb_serial),
        scrcpy_pid
            .map(|pid| pid.to_string())
            .unwrap_or_else(|| "null".to_string()),
        json_string(ssid),
        json_string(subnet),
        json_escape(note),
    );
    let temporary = state_dir.join("supervisor-status.json.tmp");
    let destination = state_dir.join("supervisor-status.json");
    if fs::write(&temporary, status).is_ok() {
        let _ = fs::remove_file(&destination);
        let _ = fs::rename(temporary, destination);
    }
}

fn extract_between<'a>(value: &'a str, start: &str, end: char) -> Option<&'a str> {
    let beginning = value.find(start)? + start.len();
    let remainder = &value[beginning..];
    let length = remainder.find(end)?;
    Some(&remainder[..length])
}

fn trusted_phone_network(
    config: &Config,
    adb_serial: &str,
) -> Result<(bool, Option<String>, Option<String>), String> {
    let wifi = run_adb(
        config,
        &["-s", adb_serial, "shell", "cmd", "wifi", "status"],
    )?;
    let ssid = wifi
        .lines()
        .find(|line| line.contains("WifiInfo: SSID:"))
        .and_then(|line| extract_between(line, "SSID: \"", '"'))
        .map(str::to_string);
    let route = run_adb(config, &["-s", adb_serial, "shell", "ip", "route"])?;
    let subnet = route
        .lines()
        .find(|line| line.split_whitespace().any(|token| token.contains("wlan")))
        .and_then(|line| line.split_whitespace().next())
        .filter(|token| token.contains('/') && token.contains('.'))
        .map(str::to_string);

    let trusted = match (&ssid, &subnet) {
        (Some(ssid), Some(subnet)) => config
            .trusted_networks
            .iter()
            .any(|(allowed_ssid, allowed_subnet)| allowed_ssid == ssid && allowed_subnet == subnet),
        _ => false,
    };
    Ok((trusted, ssid, subnet))
}
fn device_signature(devices: &[Device]) -> String {
    if devices.is_empty() {
        return "none".to_string();
    }

    devices
        .iter()
        .map(|device| format!("{}:{}", device.serial, device.state))
        .collect::<Vec<_>>()
        .join(", ")
}

fn launch_scrcpy(config: &Config, serial: &str, log: &Log) -> Option<Child> {
    let mut command = Command::new(&config.scrcpy_path);
    command
        .current_dir(&config.base_dir)
        .env("ADB", &config.adb_path)
        .arg(format!("--serial={serial}"))
        .args(&config.scrcpy_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    match command.spawn() {
        Ok(child) => {
            log.write(&format!("started scrcpy for {serial}, pid={}", child.id()));
            Some(child)
        }
        Err(error) => {
            log.write(&format!("failed to start scrcpy for {serial}: {error}"));
            None
        }
    }
}

fn stop_child(child: &mut Child, log: &Log, reason: &str) {
    log.write(&format!("stopping scrcpy pid={}: {reason}", child.id()));
    let _ = child.kill();
    let _ = child.wait();
}

fn main() {
    let base_dir = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    let log = match Log::initialize(&base_dir) {
        Ok(log) => log,
        Err(_) => return,
    };

    let _instance_mutex = match acquire_single_instance() {
        Some(handle) => handle,
        None => return,
    };

    let mut config = match Config::load(base_dir) {
        Ok(config) => config,
        Err(error) => {
            log.write(&format!("configuration error: {error}"));
            return;
        }
    };

    if !config.adb_path.is_file() {
        log.write(&format!(
            "configuration error: adb not found at {}",
            config.adb_path.display()
        ));
        return;
    }
    if !config.scrcpy_path.is_file() {
        log.write(&format!(
            "configuration error: scrcpy not found at {}",
            config.scrcpy_path.display()
        ));
        return;
    }

    log.write("supervisor starting");

    let _ = run_adb(&config, &["kill-server"]);
    if let Err(error) = run_adb(&config, &["start-server"]) {
        log.write(&format!("ADB startup error: {error}"));
        return;
    }
    log.write("ADB server started with mDNS discovery");

    let mut child: Option<Child> = None;
    let mut active_serial: Option<String> = None;
    let mut retry_at: Option<Instant> = None;
    let mut disconnected_at: Option<Instant> = None;
    let mut last_signature = String::new();
    let mut last_multiple_warning = false;
    let mut hardware_cache: Vec<(String, String)> = Vec::new();
    let mut next_discovery_at = Instant::now();
    let mut last_mdns_endpoint = String::new();
    let mut paused = !config.auto_connect;
    let mut network_trusted = false;
    let mut current_ssid: Option<String> = None;
    let mut current_subnet: Option<String> = None;
    let mut last_probe_serial: Option<String> = None;
    let mut next_network_probe = Instant::now();
    let mut network_note = String::new();
    let mut last_rejected_network = String::new();

    loop {
        if let Some(command) = read_control_command(&config.base_dir) {
            match command.as_str() {
                "restart" | "reload" => {
                    match Config::load(config.base_dir.clone()) {
                        Ok(loaded) => config = loaded,
                        Err(error) => log.write(&format!("configuration reload failed: {error}")),
                    }
                    if command == "restart" {
                        paused = !config.auto_connect;
                        if let Some(mut running) = child.take() {
                            stop_child(&mut running, &log, "manager restart");
                        }
                        active_serial = None;
                        retry_at = None;
                        disconnected_at = None;
                        last_probe_serial = None;
                        next_discovery_at = Instant::now();
                        next_network_probe = Instant::now();
                        log.write("manager requested restart");
                    } else {
                        log.write("manager reloaded configuration");
                    }
                }
                "connect" => {
                    match Config::load(config.base_dir.clone()) {
                        Ok(loaded) => config = loaded,
                        Err(error) => log.write(&format!("configuration reload failed: {error}")),
                    }
                    paused = false;
                    active_serial = None;
                    retry_at = None;
                    disconnected_at = None;
                    next_discovery_at = Instant::now();
                    log.write("manager enabled phone connection");
                }
                "pause" | "stop" => {
                    paused = true;
                    if let Some(mut running) = child.take() {
                        stop_child(&mut running, &log, "manager pause");
                    }
                    active_serial = None;
                    retry_at = None;
                    disconnected_at = None;
                    log.write("manager paused automatic control");
                }
                "resume" | "start" | "reconnect" => {
                    paused = false;
                    if command == "reconnect" {
                        if let Some(serial) = active_serial.take() {
                            let _ = run_adb(&config, &["disconnect", &serial]);
                        }
                        if let Some(mut running) = child.take() {
                            stop_child(&mut running, &log, "manager reconnect");
                        }
                        next_discovery_at = Instant::now();
                    }
                    active_serial = None;
                    retry_at = None;
                    disconnected_at = None;
                    log.write(&format!("manager executed {command}"));
                }
                "disconnect" => {
                    paused = true;
                    if let Some(serial) = active_serial.take() {
                        let _ = run_adb(&config, &["disconnect", &serial]);
                    }
                    if let Some(mut running) = child.take() {
                        stop_child(&mut running, &log, "manager disconnect");
                    }
                    retry_at = None;
                    disconnected_at = None;
                    log.write("manager disconnected the active device");
                }
                _ => log.write(&format!("ignored unknown manager command: {command}")),
            }
        }

        let devices = match list_devices(&config) {
            Ok(devices) => devices,
            Err(error) => {
                log.write(&format!("ADB polling error: {error}"));
                write_status_file(
                    &config.base_dir,
                    false,
                    None,
                    child.as_ref().map(Child::id),
                    paused,
                    false,
                    current_ssid.as_deref(),
                    current_subnet.as_deref(),
                    &error,
                );
                thread::sleep(config.poll_interval);
                continue;
            }
        };

        let signature = device_signature(&devices);
        if signature != last_signature {
            log.write(&format!("ADB devices changed: {signature}"));
            last_signature = signature;
            hardware_cache.clear();
        }

        let selected_target = select_target(&config, &devices, &mut hardware_cache);
        let multiple_authorized = config.device_serial.is_none()
            && devices
                .iter()
                .filter(|device| device.state == "device")
                .count()
                > 1;
        if multiple_authorized && !last_multiple_warning {
            log.write("multiple authorized devices found; set device_serial in config.ini");
        }
        last_multiple_warning = multiple_authorized;

        if let Some(serial) = selected_target.as_deref() {
            if last_probe_serial.as_deref() != Some(serial) || Instant::now() >= next_network_probe
            {
                match trusted_phone_network(&config, serial) {
                    Ok((trusted, ssid, subnet)) => {
                        network_trusted = trusted;
                        current_ssid = ssid;
                        current_subnet = subnet;
                        network_note = if trusted {
                            "当前手机网络已列入可信网络".to_string()
                        } else if config.trusted_networks.is_empty() {
                            "尚未配置可信网络，已阻止自动控制".to_string()
                        } else {
                            "当前手机网络不在可信列表中，已阻止自动控制".to_string()
                        };
                    }
                    Err(error) => {
                        network_trusted = false;
                        current_ssid = None;
                        current_subnet = None;
                        network_note = format!("无法读取手机网络状态：{error}");
                    }
                }
                last_probe_serial = Some(serial.to_string());
                next_network_probe = Instant::now() + Duration::from_secs(10);
            }
        } else {
            network_trusted = false;
            current_ssid = None;
            current_subnet = None;
            last_probe_serial = None;
            network_note = "未发现已绑定的手机".to_string();
        }

        if !paused && selected_target.is_none() && Instant::now() >= next_discovery_at {
            next_discovery_at = Instant::now() + Duration::from_secs(5);
            match mdns_connect_endpoint(&config) {
                Ok(Some(endpoint)) => {
                    let is_new = endpoint != last_mdns_endpoint;
                    if is_new {
                        log.write(&format!("mDNS discovery found {endpoint}"));
                        last_mdns_endpoint = endpoint.clone();
                    }
                    if let Err(error) = run_adb(&config, &["connect", &endpoint]) {
                        if is_new {
                            log.write(&format!("ADB connect failed for {endpoint}: {error}"));
                        }
                    }
                }
                Ok(None) => last_mdns_endpoint.clear(),
                Err(error) => {
                    if last_mdns_endpoint.is_empty() {
                        log.write(&format!("mDNS discovery error: {error}"));
                    }
                }
            }
        }

        let mut target = if paused {
            None
        } else {
            selected_target.clone()
        };
        if target.is_some() && !network_trusted {
            let rejected = format!(
                "{}|{}",
                current_ssid.as_deref().unwrap_or("unknown"),
                current_subnet.as_deref().unwrap_or("unknown")
            );
            if rejected != last_rejected_network {
                log.write(&format!(
                    "blocked automatic control: {} ({rejected})",
                    network_note
                ));
                last_rejected_network = rejected;
            }
            target = None;
        } else if network_trusted {
            last_rejected_network.clear();
        }

        if let Some(serial) = target {
            disconnected_at = None;

            if active_serial.as_deref() != Some(serial.as_str()) {
                if let Some(mut running) = child.take() {
                    stop_child(&mut running, &log, "active device changed");
                }
                active_serial = Some(serial.clone());
                retry_at = None;
                child = launch_scrcpy(&config, &serial, &log);
                if child.is_none() {
                    retry_at = Some(Instant::now() + config.restart_delay);
                }
            } else if let Some(running) = child.as_mut() {
                match running.try_wait() {
                    Ok(Some(status)) => {
                        child = None;
                        log.write(&format!("scrcpy exited with status {status}"));
                        if status.success() {
                            retry_at = None;
                        } else {
                            retry_at = Some(Instant::now() + config.restart_delay);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log.write(&format!("cannot check scrcpy process: {error}"));
                        retry_at = Some(Instant::now() + config.restart_delay);
                    }
                }
            } else if retry_at.map(|time| Instant::now() >= time).unwrap_or(false) {
                retry_at = None;
                child = launch_scrcpy(&config, &serial, &log);
                if child.is_none() {
                    retry_at = Some(Instant::now() + config.restart_delay);
                }
            }
        } else {
            active_serial = None;
            retry_at = None;

            if let Some(running) = child.as_mut() {
                match running.try_wait() {
                    Ok(Some(_)) => {
                        child = None;
                        disconnected_at = None;
                    }
                    Ok(None) => {
                        let since = *disconnected_at.get_or_insert_with(Instant::now);
                        if since.elapsed() >= Duration::from_secs(2) {
                            let mut running = child.take().expect("checked above");
                            stop_child(&mut running, &log, "target device disconnected");
                            disconnected_at = None;
                        }
                    }
                    Err(error) => {
                        log.write(&format!("cannot check scrcpy process: {error}"));
                    }
                }
            } else {
                disconnected_at = None;
            }
        }

        write_status_file(
            &config.base_dir,
            selected_target.is_some(),
            selected_target.as_deref().or(active_serial.as_deref()),
            child.as_ref().map(Child::id),
            paused,
            network_trusted,
            current_ssid.as_deref(),
            current_subnet.as_deref(),
            &network_note,
        );

        thread::sleep(config.poll_interval);
    }
}
