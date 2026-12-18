use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "windows")]
use sha2::{Digest, Sha256};
#[cfg(target_os = "windows")]
use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
#[cfg(target_os = "windows")]
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::{
        Console::SetConsoleOutputCP,
        Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ,
        },
    },
};

pub(super) const COMPONENT_VERSION: &str = "v4.18.13";
pub(super) const REQUEST_FILE: &str = "personal-qq.request.json";
pub(super) const STATUS_FILE: &str = "personal-qq.status.json";
const COMPONENT_FILE: &str = "personal-qq.component.json";
const RELEASE_API_URL: &str = "https://api.github.com/repos/NapNeko/NapCatQQ/releases/latest";
const FALLBACK_ARCHIVE_NAME: &str = "NapCat.Shell-v4.18.13.zip";
const FALLBACK_DOWNLOAD_URL: &str =
    "https://github.com/NapNeko/NapCatQQ/releases/download/v4.18.13/NapCat.Shell.zip";
const FALLBACK_ARCHIVE_SHA256: &str =
    "85bb5b889caa61a5e671bf1b07ddb27d8b0a69f5a68016a3480aeff2ae220d03";
const FALLBACK_ARCHIVE_SIZE: u64 = 29_430_771;
const RELEASE_METADATA_MAX_BYTES: u64 = 2 * 1024 * 1024;
const RELEASE_CACHE_MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
const QRCODE_MAX_BYTES: u64 = 2 * 1024 * 1024;
const CONTROL_JSON_MAX_BYTES: u64 = 64 * 1024;
const NAPCAT_WEBUI_PORT: u16 = 6099;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const PNG_IEND: &[u8; 12] = b"\0\0\0\0IEND\xaeB`\x82";
const MISSING_QQ_MESSAGE: &str = "未检测到已安装的官方 Windows QQ；请先从 QQ 官网安装后再重试";
const LOGIN_REQUIRED_MESSAGE: &str =
    "个人 QQ 组件已启动；登录二维码会显示在本网页和启动器窗口，并自动打开为图片";
const NAPCAT_LOGIN_ENV_KEYS: &[&str] = &[
    "NAPCAT_QUICK_ACCOUNT",
    "NAPCAT_QUICK_PASSWORD",
    "NAPCAT_QUICK_PASSWORD_MD5",
];
const EXTRACT_SCRIPT: &str = r#"param(
  [Parameter(Mandatory = $true)][string]$ArchivePath,
  [Parameter(Mandatory = $true)][string]$DestinationPath
)
$ErrorActionPreference = 'Stop'
Expand-Archive -LiteralPath $ArchivePath -DestinationPath $DestinationPath -Force
"#;
const NAPCAT_START_GATE_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
while (-not (Test-Path -LiteralPath $env:DICE_KEEPER_NAPCAT_START_GATE -PathType Leaf)) {
  Start-Sleep -Milliseconds 50
}
& $env:DICE_KEEPER_NAPCAT_LAUNCHER $env:DICE_KEEPER_QQ_EXECUTABLE $env:DICE_KEEPER_NAPCAT_INJECT
exit $LASTEXITCODE
"#;

#[cfg(target_os = "windows")]
pub(super) enum StartResult {
    Started(ManagedPersonalQq),
    MissingQq,
}

#[cfg(target_os = "windows")]
pub(super) struct ManagedPersonalQq {
    pub(super) child: Child,
    pub(super) qrcode_watcher: QrcodeWatcher,
    pub(super) start_gate: PathBuf,
    pub(super) component_version: String,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum PersonalQqRequestAction {
    #[default]
    Start,
    Switch,
}

#[derive(Debug, Deserialize)]
struct PersonalQqRequest {
    requested: bool,
    risk_acknowledged: bool,
    #[serde(default)]
    action: PersonalQqRequestAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NapcatRelease {
    version: String,
    archive_name: String,
    download_url: String,
    sha256: String,
    archive_size: u64,
}

#[cfg(target_os = "windows")]
pub(super) struct QrcodeWatcher {
    cancel: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
struct QrcodeRefresh {
    runtime: PathBuf,
    token: String,
}

#[cfg(target_os = "windows")]
impl QrcodeWatcher {
    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for QrcodeWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone, Copy)]
enum RegistryCandidateKind {
    Executable,
    InstallDirectory,
    UninstallCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PersonalQqConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub risk_acknowledged: bool,
    #[serde(default = "default_component_version")]
    pub component_version: String,
}

impl Default for PersonalQqConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            risk_acknowledged: false,
            component_version: default_component_version(),
        }
    }
}

fn default_component_version() -> String {
    COMPONENT_VERSION.to_owned()
}

pub(super) fn control_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("control")
}

pub(super) fn qrcode_path(data_dir: &Path) -> PathBuf {
    control_dir(data_dir).join("personal-qq.qrcode.png")
}

pub(super) fn clear_qrcode(data_dir: &Path) -> Result<(), String> {
    remove_file_if_exists(&qrcode_path(data_dir))
        .map_err(|error| format!("cannot remove the previous QQ login QR code: {error}"))
}

fn remove_file_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn clear_account_selection(data_dir: &Path, runtime: &Path) -> Result<(), String> {
    clear_qrcode(data_dir)?;
    remove_file_if_exists(&login_qrcode_path(runtime)).map_err(|error| {
        format!(
            "cannot remove the previous NapCat login QR code before switching accounts: {error}"
        )
    })?;

    let config_dir = runtime.join("config");
    clear_webui_auto_login(&config_dir.join("webui.json"))?;
    clear_login_environment(&config_dir.join(".env"))
}

fn clear_webui_auto_login(path: &Path) -> Result<(), String> {
    let Some(content) = read_bounded_optional_file(path)? else {
        return Ok(());
    };
    let mut config: Value = serde_json::from_slice(&content)
        .map_err(|error| format!("cannot read the NapCat WebUI configuration: {error}"))?;
    let object = config
        .as_object_mut()
        .ok_or_else(|| "NapCat WebUI configuration is not a JSON object".to_owned())?;
    object.insert("autoLoginAccount".to_owned(), Value::String(String::new()));
    replace_file_atomically(path, &serde_json::to_vec_pretty(&config).map_err(display)?)
}

fn clear_login_environment(path: &Path) -> Result<(), String> {
    let Some(content) = read_bounded_optional_file(path)? else {
        return Ok(());
    };
    let content = String::from_utf8(content)
        .map_err(|_| "NapCat login environment file is not UTF-8".to_owned())?;
    let filtered = content
        .split_inclusive('\n')
        .filter(|line| {
            let Some((key, _)) = line.split_once('=') else {
                return true;
            };
            !NAPCAT_LOGIN_ENV_KEYS.contains(&key.trim())
        })
        .collect::<String>();
    if filtered != content {
        replace_file_atomically(path, filtered.as_bytes())?;
    }
    Ok(())
}

fn read_bounded_optional_file(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !metadata.is_file() || metadata.len() > CONTROL_JSON_MAX_BYTES {
        return Err(format!(
            "NapCat account-selection file is invalid or larger than {CONTROL_JSON_MAX_BYTES} bytes"
        ));
    }
    fs::read(path).map(Some).map_err(display)
}

fn replace_file_atomically(path: &Path, content: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "NapCat configuration file has no parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(display)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "NapCat configuration file name is invalid".to_owned())?;
    let temporary = parent.join(format!("{file_name}.switch.new"));
    fs::write(&temporary, content).map_err(display)?;
    remove_file_if_exists(path).map_err(display)?;
    fs::rename(temporary, path).map_err(display)
}

fn disable_switch_webui(runtime: &Path) -> Result<(), String> {
    let path = runtime.join("config").join("webui.json");
    let Some(content) = read_bounded_optional_file(&path)? else {
        return Ok(());
    };
    let mut config: Value = serde_json::from_slice(&content).map_err(display)?;
    let object = config
        .as_object_mut()
        .ok_or_else(|| "NapCat WebUI configuration is not a JSON object".to_owned())?;
    object.insert("disableWebUI".to_owned(), Value::Bool(true));
    replace_file_atomically(&path, &serde_json::to_vec_pretty(&config).map_err(display)?)
}

#[cfg(target_os = "windows")]
fn webui_password_hash(token: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{token}.napcat").as_bytes()))
}

pub(super) fn request_pending(control_dir: &Path) -> bool {
    control_dir.join(REQUEST_FILE).is_file()
}

pub(super) fn consume_request(control_dir: &Path) -> Result<(), String> {
    match fs::remove_file(control_dir.join(REQUEST_FILE)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn read_request_action(control_dir: &Path) -> Result<PersonalQqRequestAction, String> {
    let request_path = control_dir.join(REQUEST_FILE);
    let metadata = fs::metadata(&request_path).map_err(|error| error.to_string())?;
    if metadata.len() > CONTROL_JSON_MAX_BYTES {
        return Err("personal QQ request file is unexpectedly large".into());
    }
    let request: PersonalQqRequest =
        serde_json::from_reader(File::open(request_path).map_err(display)?).map_err(display)?;
    if !request.requested || !request.risk_acknowledged {
        return Err("personal QQ request is missing risk acknowledgement".into());
    }
    Ok(request.action)
}

pub(super) fn write_status(control_dir: &Path, state: &str, message: &str) -> Result<(), String> {
    fs::create_dir_all(control_dir).map_err(display)?;
    let target = control_dir.join(STATUS_FILE);
    let temporary = control_dir.join("personal-qq.status.new.json");
    let updated_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let component_version = active_component_version(control_dir);
    let content = serde_json::to_vec_pretty(&json!({
        "schema_version":1,
        "component":"NapCat",
        "component_version":component_version,
        "state":state,
        "message":message,
        "updated_at":updated_at,
    }))
    .map_err(display)?;
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)
        .map_err(display)?;
    file.write_all(&content).map_err(display)?;
    file.sync_all().map_err(display)?;
    drop(file);
    if target.exists() {
        fs::remove_file(&target).map_err(display)?;
    }
    fs::rename(temporary, target).map_err(display)
}

fn active_component_version(control_dir: &Path) -> String {
    let path = control_dir.join(COMPONENT_FILE);
    let Ok(file) = File::open(path) else {
        return COMPONENT_VERSION.to_owned();
    };
    let Ok(value) = serde_json::from_reader::<_, Value>(file) else {
        return COMPONENT_VERSION.to_owned();
    };
    value
        .get("component_version")
        .and_then(Value::as_str)
        .filter(|version| valid_release_version(version))
        .unwrap_or(COMPONENT_VERSION)
        .to_owned()
}

pub(super) fn write_component_version(control_dir: &Path, version: &str) -> Result<(), String> {
    if !valid_release_version(version) {
        return Err("invalid NapCat component version".into());
    }
    fs::create_dir_all(control_dir).map_err(display)?;
    let target = control_dir.join(COMPONENT_FILE);
    let temporary = control_dir.join("personal-qq.component.new.json");
    fs::write(
        &temporary,
        serde_json::to_vec_pretty(&json!({
            "schema_version":1,
            "component":"NapCat",
            "component_version":version,
        }))
        .map_err(display)?,
    )
    .map_err(display)?;
    if target.exists() {
        fs::remove_file(&target).map_err(display)?;
    }
    fs::rename(temporary, target).map_err(display)
}

fn write_missing_qq_status(control_dir: &Path) -> Result<(), String> {
    write_status(control_dir, "missing_qq", MISSING_QQ_MESSAGE)
}

#[cfg(target_os = "windows")]
pub(super) fn start(
    data_dir: &Path,
    web_port: u16,
    onebot_token: &str,
    preferred_version: Option<&str>,
    allow_update: bool,
    force_fresh_qrcode: bool,
) -> Result<StartResult, String> {
    let control = control_dir(data_dir);
    let Some(qq_executable) = find_installed_qq() else {
        write_missing_qq_status(&control)?;
        return Ok(StartResult::MissingQq);
    };
    if allow_update {
        write_status(
            &control,
            "downloading",
            "正在检查 NapCat 官方最新稳定版并校验发布摘要",
        )?;
    } else {
        write_status(
            &control,
            "rolling_back",
            "正在启动上一个已验证的 NapCat 版本，本次不检查更新",
        )?;
    }
    let (runtime, component_version) =
        prepare_managed_runtime(data_dir, preferred_version, allow_update)?;
    if force_fresh_qrcode {
        clear_account_selection(data_dir, &runtime)?;
    }
    write_status(&control, "configuring", "正在生成本机反向连接配置")?;
    write_runtime_config(&runtime, web_port, onebot_token, force_fresh_qrcode)?;
    clear_qrcode(data_dir)?;

    let log_dir = data_dir.join("qq-connector").join("logs");
    fs::create_dir_all(&log_dir).map_err(display)?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join("napcat.log"))
        .map_err(display)?;
    let error_log = log.try_clone().map_err(display)?;
    write_status(&control, "login_required", LOGIN_REQUIRED_MESSAGE)?;
    let (child, start_gate) =
        launch_napcat(&runtime, &qq_executable, log, error_log, force_fresh_qrcode)?;
    let refresh = force_fresh_qrcode.then(|| QrcodeRefresh {
        runtime: runtime.clone(),
        token: onebot_token.to_owned(),
    });
    let qrcode_watcher = watch_for_login_qrcode(&runtime, qrcode_path(data_dir), refresh);
    Ok(StartResult::Started(ManagedPersonalQq {
        child,
        qrcode_watcher,
        start_gate,
        component_version,
    }))
}

#[cfg(target_os = "windows")]
fn launch_napcat(
    runtime: &Path,
    qq_executable: &Path,
    log: File,
    error_log: File,
    clear_login_environment: bool,
) -> Result<(Child, PathBuf), String> {
    let patch_package = runtime.join("qqnt.json");
    let load_path = runtime.join("loadNapCat.js");
    let inject_path = runtime.join("NapCatWinBootHook.dll");
    let launcher_path = runtime.join("NapCatWinBootMain.exe");
    let main_path = runtime.join("napcat.mjs");
    let main_url_path = main_path.to_string_lossy().replace('\\', "/");
    fs::write(
        &load_path,
        format!("(async () => {{await import(\"file:///{main_url_path}\")}})()\r\n"),
    )
    .map_err(display)?;

    let qrcode = login_qrcode_path(runtime);
    match fs::remove_file(&qrcode) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot remove the previous QQ login QR code before restart: {error}"
            ));
        }
    }
    let start_gate = runtime.join("napcat.start.gate");
    match fs::remove_file(&start_gate) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot reset the managed QQ process start gate: {error}"
            ));
        }
    }
    unsafe {
        SetConsoleOutputCP(65001);
    }
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            NAPCAT_START_GATE_SCRIPT,
        ])
        .current_dir(runtime)
        .env("DICE_KEEPER_NAPCAT_START_GATE", &start_gate)
        .env("DICE_KEEPER_NAPCAT_LAUNCHER", &launcher_path)
        .env("DICE_KEEPER_QQ_EXECUTABLE", qq_executable)
        .env("DICE_KEEPER_NAPCAT_INJECT", &inject_path)
        .env("NAPCAT_PATCH_PACKAGE", patch_package)
        .env("NAPCAT_LOAD_PATH", &load_path)
        .env("NAPCAT_INJECT_PATH", &inject_path)
        .env("NAPCAT_LAUNCHER_PATH", &launcher_path)
        .env("NAPCAT_MAIN_PATH", main_url_path)
        .env("NAPCAT_WORKDIR", runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if clear_login_environment {
        for key in NAPCAT_LOGIN_ENV_KEYS {
            command.env_remove(key);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot start the managed personal QQ component: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "cannot capture the managed personal QQ output".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "cannot capture the managed personal QQ error output".to_owned())?;
    relay_napcat_output(stdout, log, io::stdout());
    relay_napcat_output(stderr, error_log, io::stderr());
    Ok((child, start_gate))
}

#[cfg(target_os = "windows")]
fn relay_napcat_output<R, W>(mut input: R, mut log: File, mut console: W)
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    thread::spawn(move || {
        let _ = copy_napcat_output(&mut input, &mut log, &mut console);
    });
}

#[cfg(any(target_os = "windows", test))]
fn copy_napcat_output<R: Read, L: Write, W: Write>(
    input: &mut R,
    log: &mut L,
    console: &mut W,
) -> io::Result<()> {
    let mut buffer = [0_u8; 8 * 1024];
    let mut log_available = true;
    let mut console_available = true;
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            if log_available {
                let _ = log.flush();
            }
            if console_available {
                let _ = console.flush();
            }
            return Ok(());
        }
        if log_available
            && log
                .write_all(&buffer[..count])
                .and_then(|()| log.flush())
                .is_err()
        {
            log_available = false;
        }
        if console_available
            && console
                .write_all(&buffer[..count])
                .and_then(|()| console.flush())
                .is_err()
        {
            console_available = false;
        }
    }
}

fn login_qrcode_path(runtime: &Path) -> PathBuf {
    runtime.join("cache").join("qrcode.png")
}

fn complete_qrcode_png(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file()
        || !((PNG_SIGNATURE.len() + PNG_IEND.len()) as u64..=QRCODE_MAX_BYTES)
            .contains(&metadata.len())
    {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut signature = [0_u8; PNG_SIGNATURE.len()];
    let mut ending = [0_u8; PNG_IEND.len()];
    file.read_exact(&mut signature).is_ok()
        && signature == *PNG_SIGNATURE
        && file.seek(SeekFrom::End(-(PNG_IEND.len() as i64))).is_ok()
        && file.read_exact(&mut ending).is_ok()
        && ending == *PNG_IEND
}

#[cfg(any(target_os = "windows", test))]
fn publish_qrcode(source: &Path, target: &Path) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| "QQ login QR code target has no parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(display)?;
    let temporary = parent.join("personal-qq.qrcode.new.png");
    if temporary.exists() {
        fs::remove_file(&temporary).map_err(display)?;
    }
    fs::copy(source, &temporary).map_err(display)?;
    if !complete_qrcode_png(&temporary) {
        let _ = fs::remove_file(&temporary);
        return Err("QQ login QR code changed while it was being published".into());
    }
    if target.exists() {
        fs::remove_file(target).map_err(display)?;
    }
    fs::rename(temporary, target).map_err(display)
}

#[cfg(target_os = "windows")]
fn watch_for_login_qrcode(
    runtime: &Path,
    published_qrcode: PathBuf,
    refresh: Option<QrcodeRefresh>,
) -> QrcodeWatcher {
    let qrcode = login_qrcode_path(runtime);
    let cancel = Arc::new(AtomicBool::new(false));
    let watcher_cancel = Arc::clone(&cancel);
    let handle = thread::spawn(move || {
        if let Some(refresh) = refresh {
            if let Err(error) = refresh_login_qrcode(&refresh.token, &watcher_cancel) {
                if !watcher_cancel.load(Ordering::Acquire) {
                    eprintln!("QQ login QR refresh warning: {error}");
                }
            }
            if let Err(error) = disable_switch_webui(&refresh.runtime) {
                eprintln!("NapCat loopback control cleanup warning: {error}");
            }
        }
        for _ in 0..480 {
            if watcher_cancel.load(Ordering::Acquire) {
                return;
            }
            if complete_qrcode_png(&qrcode) {
                if watcher_cancel.load(Ordering::Acquire) {
                    return;
                }
                if let Err(error) = publish_qrcode(&qrcode, &published_qrcode) {
                    eprintln!("QQ login QR publish warning: {error}");
                    thread::sleep(Duration::from_millis(250));
                    continue;
                }
                let opened = Command::new("powershell.exe")
                    .args([
                        "-NoLogo",
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        "Start-Process -FilePath $env:DICE_KEEPER_QR_PATH",
                    ])
                    .env("DICE_KEEPER_QR_PATH", &published_qrcode)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
                if opened {
                    println!("QQ login QR code opened. Scan it with the QQ mobile app.");
                } else {
                    eprintln!(
                        "QQ login QR code is ready in the web page, but Windows could not open the image viewer."
                    );
                }
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
        if !watcher_cancel.load(Ordering::Acquire) {
            eprintln!(
                "QQ login QR code was not generated within 120 seconds; inspect data/qq-connector/logs/napcat.log."
            );
        }
    });
    QrcodeWatcher {
        cancel,
        handle: Some(handle),
    }
}

#[cfg(target_os = "windows")]
fn refresh_login_qrcode(token: &str, cancel: &AtomicBool) -> Result<(), String> {
    let login_url = format!("http://127.0.0.1:{NAPCAT_WEBUI_PORT}/api/auth/login");
    let refresh_url = format!("http://127.0.0.1:{NAPCAT_WEBUI_PORT}/api/QQLogin/RefreshQRcode");
    let login_body = json!({"hash":webui_password_hash(token)}).to_string();

    for _ in 0..120 {
        if cancel.load(Ordering::Acquire) {
            return Err("QQ login QR refresh was cancelled".into());
        }
        let login = curl_json(&login_url, &login_body, None);
        let credential = login
            .as_ref()
            .ok()
            .filter(|response| response.get("code").and_then(Value::as_i64) == Some(0))
            .and_then(|response| response.pointer("/data/Credential"))
            .and_then(Value::as_str);
        if let Some(credential) = credential {
            let authorization = format!("Authorization: Bearer {credential}");
            let response = curl_json(&refresh_url, "{}", Some(&authorization))?;
            if response.get("code").and_then(Value::as_i64) == Some(0) {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err("NapCat did not accept a fresh login QR request within 60 seconds".into())
}

#[cfg(target_os = "windows")]
fn curl_json(url: &str, body: &str, authorization: Option<&str>) -> Result<Value, String> {
    let mut command = Command::new("curl.exe");
    command.args([
        "--silent",
        "--show-error",
        "--fail",
        "--connect-timeout",
        "1",
        "--max-time",
        "2",
        "--max-filesize",
        "65536",
        "--request",
        "POST",
        "--header",
        "Content-Type: application/json",
    ]);
    if let Some(authorization) = authorization {
        command.args(["--header", authorization]);
    }
    let output = command
        .args(["--data-binary", body, url])
        .output()
        .map_err(|error| format!("cannot call the local NapCat login endpoint: {error}"))?;
    if !output.status.success() {
        return Err("the local NapCat login endpoint is not ready".into());
    }
    if output.stdout.len() > CONTROL_JSON_MAX_BYTES as usize {
        return Err("the local NapCat login endpoint returned too much data".into());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| "the local NapCat login endpoint returned invalid JSON".to_owned())
}

#[cfg(target_os = "windows")]
fn find_installed_qq() -> Option<PathBuf> {
    let mut candidates = registry_qq_candidates();
    append_common_qq_candidates(&mut candidates);
    first_existing_qq(candidates)
}

#[cfg(target_os = "windows")]
fn registry_qq_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            for key in [
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\QQ.exe",
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\QQ.exe",
            ] {
                if let Some(value) = query_registry_string(hive, key, None, view) {
                    push_registry_candidate(
                        &mut candidates,
                        &value.to_string_lossy(),
                        RegistryCandidateKind::Executable,
                    );
                }
            }

            for key in [
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\QQ",
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\QQNT",
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Tencent QQ",
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\QQ",
                r"SOFTWARE\Tencent\QQ",
                r"SOFTWARE\Tencent\QQNT",
            ] {
                for (value_name, kind) in [
                    ("InstallLocation", RegistryCandidateKind::InstallDirectory),
                    ("InstallPath", RegistryCandidateKind::InstallDirectory),
                    ("Path", RegistryCandidateKind::InstallDirectory),
                    ("DisplayIcon", RegistryCandidateKind::Executable),
                    ("UninstallString", RegistryCandidateKind::UninstallCommand),
                ] {
                    if let Some(value) = query_registry_string(hive, key, Some(value_name), view) {
                        push_registry_candidate(&mut candidates, &value.to_string_lossy(), kind);
                    }
                }
            }
        }
    }
    candidates
}

#[cfg(target_os = "windows")]
fn query_registry_string(
    hive: HKEY,
    subkey: &str,
    value_name: Option<&str>,
    view: u32,
) -> Option<OsString> {
    let subkey: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let value_name =
        value_name.map(|name| name.encode_utf16().chain(Some(0)).collect::<Vec<u16>>());
    let value_name = value_name
        .as_ref()
        .map_or(ptr::null(), |name| name.as_ptr());
    let mut key: HKEY = ptr::null_mut();
    let opened = unsafe { RegOpenKeyExW(hive, subkey.as_ptr(), 0, KEY_READ | view, &mut key) };
    if opened != ERROR_SUCCESS {
        return None;
    }

    let result = (|| {
        let mut value_type = 0;
        let mut byte_count = 0;
        let queried = unsafe {
            RegQueryValueExW(
                key,
                value_name,
                ptr::null_mut(),
                &mut value_type,
                ptr::null_mut(),
                &mut byte_count,
            )
        };
        if queried != ERROR_SUCCESS
            || !matches!(value_type, REG_SZ | REG_EXPAND_SZ)
            || byte_count < 2
        {
            return None;
        }

        let mut buffer = vec![0_u16; (byte_count as usize).div_ceil(2)];
        let queried = unsafe {
            RegQueryValueExW(
                key,
                value_name,
                ptr::null_mut(),
                &mut value_type,
                buffer.as_mut_ptr().cast(),
                &mut byte_count,
            )
        };
        if queried != ERROR_SUCCESS || !matches!(value_type, REG_SZ | REG_EXPAND_SZ) {
            return None;
        }
        let length = buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(buffer.len());
        Some(OsString::from_wide(&buffer[..length]))
    })();
    unsafe {
        RegCloseKey(key);
    }
    result
}

fn push_registry_candidate(
    candidates: &mut Vec<PathBuf>,
    value: &str,
    kind: RegistryCandidateKind,
) {
    let expanded = expand_percent_variables(value, |name| {
        env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    });
    if let Some(candidate) = registry_candidate(&expanded, kind) {
        if !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }
}

fn registry_candidate(value: &str, kind: RegistryCandidateKind) -> Option<PathBuf> {
    let candidate = match kind {
        RegistryCandidateKind::Executable => command_executable(value)?.to_owned(),
        RegistryCandidateKind::InstallDirectory => {
            let value = value.trim().trim_matches('"');
            if value.is_empty() {
                return None;
            }
            if windows_file_name(value).eq_ignore_ascii_case("QQ.exe") {
                value.to_owned()
            } else {
                join_windows_path(value, "QQ.exe")
            }
        }
        RegistryCandidateKind::UninstallCommand => {
            let uninstaller = command_executable(value)?;
            let separator = uninstaller.rfind(['\\', '/'])?;
            join_windows_path(&uninstaller[..separator], "QQ.exe")
        }
    };
    windows_file_name(&candidate)
        .eq_ignore_ascii_case("QQ.exe")
        .then(|| PathBuf::from(candidate))
}

fn command_executable(value: &str) -> Option<&str> {
    let value = value.trim();
    if let Some(quoted) = value.strip_prefix('"') {
        let end = quoted.find('"')?;
        return Some(&quoted[..end]);
    }
    let lower = value.to_ascii_lowercase();
    let end = lower.find(".exe")? + ".exe".len();
    Some(value[..end].trim())
}

fn windows_file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn join_windows_path(directory: &str, file_name: &str) -> String {
    let directory = directory.trim_end_matches(['\\', '/']);
    let separator = if directory.contains('\\') { '\\' } else { '/' };
    format!("{directory}{separator}{file_name}")
}

fn expand_percent_variables(value: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    let mut expanded = String::with_capacity(value.len());
    let mut remaining = value;
    while let Some(start) = remaining.find('%') {
        expanded.push_str(&remaining[..start]);
        let after_start = &remaining[start + 1..];
        let Some(end) = after_start.find('%') else {
            expanded.push_str(&remaining[start..]);
            return expanded;
        };
        let name = &after_start[..end];
        if let Some(replacement) = lookup(name) {
            expanded.push_str(&replacement);
        } else {
            expanded.push('%');
            expanded.push_str(name);
            expanded.push('%');
        }
        remaining = &after_start[end + 1..];
    }
    expanded.push_str(remaining);
    expanded
}

fn append_program_files_candidates(candidates: &mut Vec<PathBuf>, root: &Path) {
    for relative in [
        ["Tencent", "QQNT", "QQ.exe"].as_slice(),
        ["Tencent", "QQ", "QQ.exe"].as_slice(),
        ["Tencent", "QQ", "Bin", "QQ.exe"].as_slice(),
        ["QQ", "QQ.exe"].as_slice(),
    ] {
        candidates.push(
            relative
                .iter()
                .fold(root.to_path_buf(), |path, part| path.join(part)),
        );
    }
}

fn append_local_app_data_candidates(candidates: &mut Vec<PathBuf>, root: &Path) {
    for relative in [
        ["Programs", "Tencent", "QQ", "QQ.exe"].as_slice(),
        ["Programs", "Tencent", "QQNT", "QQ.exe"].as_slice(),
        ["Programs", "QQ", "QQ.exe"].as_slice(),
        ["Tencent", "QQNT", "QQ.exe"].as_slice(),
        ["Tencent", "QQ", "QQ.exe"].as_slice(),
    ] {
        candidates.push(
            relative
                .iter()
                .fold(root.to_path_buf(), |path, part| path.join(part)),
        );
    }
}

#[cfg(target_os = "windows")]
fn append_common_qq_candidates(candidates: &mut Vec<PathBuf>) {
    for variable in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(variable) {
            append_program_files_candidates(candidates, Path::new(&root));
        }
    }
    if let Some(root) = env::var_os("LOCALAPPDATA") {
        append_local_app_data_candidates(candidates, Path::new(&root));
    }
}

fn first_existing_qq(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|candidate| {
        windows_file_name(&candidate.to_string_lossy()).eq_ignore_ascii_case("QQ.exe")
            && candidate.is_file()
    })
}

fn fallback_release() -> NapcatRelease {
    NapcatRelease {
        version: COMPONENT_VERSION.to_owned(),
        archive_name: FALLBACK_ARCHIVE_NAME.to_owned(),
        download_url: FALLBACK_DOWNLOAD_URL.to_owned(),
        sha256: FALLBACK_ARCHIVE_SHA256.to_owned(),
        archive_size: FALLBACK_ARCHIVE_SIZE,
    }
}

fn valid_release_version(version: &str) -> bool {
    let Some(numbers) = version
        .strip_prefix('v')
        .or_else(|| version.strip_prefix('V'))
    else {
        return false;
    };
    let parts = numbers.split('.').collect::<Vec<_>>();
    (3..=4).contains(&parts.len())
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 10 && part.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn release_version_parts(version: &str) -> Option<Vec<u64>> {
    if !valid_release_version(version) {
        return None;
    }
    version[1..]
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

fn compare_release_versions(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    let mut left = release_version_parts(left)?;
    let mut right = release_version_parts(right)?;
    let length = left.len().max(right.len());
    left.resize(length, 0);
    right.resize(length, 0);
    Some(left.cmp(&right))
}

fn parse_release_metadata(value: &Value) -> Result<NapcatRelease, String> {
    if value.get("draft").and_then(Value::as_bool) != Some(false)
        || value.get("prerelease").and_then(Value::as_bool) != Some(false)
    {
        return Err("NapCat latest release is not a stable publication".into());
    }
    let version = value
        .get("tag_name")
        .and_then(Value::as_str)
        .filter(|version| valid_release_version(version))
        .ok_or_else(|| "NapCat release has an invalid version tag".to_owned())?;
    let asset = value
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| {
            assets.iter().find(|asset| {
                asset.get("name").and_then(Value::as_str) == Some("NapCat.Shell.zip")
                    && asset.get("state").and_then(Value::as_str) == Some("uploaded")
            })
        })
        .ok_or_else(|| "NapCat stable release has no Shell archive".to_owned())?;
    let expected_url =
        format!("https://github.com/NapNeko/NapCatQQ/releases/download/{version}/NapCat.Shell.zip");
    let download_url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .filter(|url| *url == expected_url)
        .ok_or_else(|| "NapCat release archive URL is not the expected official URL".to_owned())?;
    let size = asset
        .get("size")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    if !(1024 * 1024..=64 * 1024 * 1024).contains(&size) {
        return Err("NapCat release archive size is outside the accepted range".into());
    }
    let sha256 = asset
        .get("digest")
        .and_then(Value::as_str)
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| "NapCat release does not provide a valid SHA-256 digest".to_owned())?
        .to_ascii_lowercase();
    Ok(NapcatRelease {
        version: version.to_owned(),
        archive_name: format!("NapCat.Shell-{version}.zip"),
        download_url: download_url.to_owned(),
        sha256,
        archive_size: size,
    })
}

fn archive_download_arguments(release: &NapcatRelease) -> Vec<String> {
    [
        "--fail".to_owned(),
        "--location".to_owned(),
        "--proto".to_owned(),
        "=https".to_owned(),
        "--tlsv1.2".to_owned(),
        "--connect-timeout".to_owned(),
        "10".to_owned(),
        "--max-time".to_owned(),
        "180".to_owned(),
        "--retry".to_owned(),
        "2".to_owned(),
        "--retry-delay".to_owned(),
        "1".to_owned(),
        "--max-filesize".to_owned(),
        release.archive_size.to_string(),
        "--output".to_owned(),
    ]
    .into()
}

fn verify_archive_size(path: &Path, expected: u64) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(display)?;
    if !metadata.is_file() {
        return Err("NapCat archive path is not a regular file".into());
    }
    if metadata.len() != expected {
        return Err(format!(
            "NapCat archive size check failed: expected {expected} bytes, got {}",
            metadata.len()
        ));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn load_release_metadata(path: &Path) -> Result<NapcatRelease, String> {
    let metadata = fs::metadata(path).map_err(display)?;
    if !metadata.is_file() || metadata.len() > RELEASE_METADATA_MAX_BYTES {
        return Err("NapCat release metadata is unexpectedly large".into());
    }
    let value: Value = serde_json::from_reader(File::open(path).map_err(display)?)
        .map_err(|error| format!("cannot parse NapCat release metadata: {error}"))?;
    parse_release_metadata(&value)
}

#[cfg(target_os = "windows")]
fn latest_release(data_dir: &Path) -> Result<NapcatRelease, String> {
    let cache_dir = data_dir.join("cache");
    fs::create_dir_all(&cache_dir).map_err(display)?;
    let cached = cache_dir.join("napcat-latest-release.json");
    let cache_is_fresh = fs::metadata(&cached)
        .and_then(|metadata| metadata.modified())
        .and_then(|modified| {
            modified
                .elapsed()
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))
        })
        .is_ok_and(|age| age <= RELEASE_CACHE_MAX_AGE);
    if cache_is_fresh {
        if let Ok(release) = load_release_metadata(&cached) {
            return Ok(release);
        }
    }

    let temporary = cache_dir.join("napcat-latest-release.download.json");
    if temporary.exists() {
        fs::remove_file(&temporary).map_err(display)?;
    }
    let status = Command::new("curl.exe")
        .args([
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "10",
            "--max-time",
            "30",
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "User-Agent: DiceKeeper-Windows-Launcher",
            "--output",
        ])
        .arg(&temporary)
        .arg(RELEASE_API_URL)
        .status()
        .map_err(|error| format!("cannot check the latest NapCat release: {error}"));
    let downloaded = match status {
        Ok(status) if status.success() => load_release_metadata(&temporary),
        Ok(_) => Err("NapCat release check returned an HTTP error".into()),
        Err(error) => Err(error),
    };
    match downloaded {
        Ok(release) => {
            if cached.exists() {
                fs::remove_file(&cached).map_err(display)?;
            }
            fs::rename(&temporary, &cached).map_err(display)?;
            Ok(release)
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            load_release_metadata(&cached).map_err(|_| error)
        }
    }
}

#[cfg(target_os = "windows")]
fn prepare_managed_runtime(
    data_dir: &Path,
    preferred_version: Option<&str>,
    allow_update: bool,
) -> Result<(PathBuf, String), String> {
    let connector_dir = data_dir.join("qq-connector");
    let preferred = preferred_version
        .filter(|version| valid_release_version(version))
        .map(|version| {
            (
                connector_dir.join("napcat").join(version),
                version.to_owned(),
            )
        })
        .filter(|(runtime, _)| valid_runtime(runtime));

    if !allow_update {
        if let Some((runtime, version)) = preferred.as_ref() {
            return Ok((runtime.clone(), version.clone()));
        }
        let requested = preferred_version
            .filter(|version| valid_release_version(version))
            .unwrap_or(COMPONENT_VERSION);
        if requested != COMPONENT_VERSION {
            return Err(format!(
                "the previous verified NapCat runtime {requested} is no longer available"
            ));
        }
        let fallback = fallback_release();
        return prepare_release_runtime(data_dir, &fallback)
            .map(|runtime| (runtime, fallback.version));
    }

    let release = match latest_release(data_dir) {
        Ok(release) => release,
        Err(error) => {
            if let Some((runtime, version)) = preferred.as_ref() {
                eprintln!("NapCat update check warning: {error}; using {version}");
                return Ok((runtime.clone(), version.clone()));
            }
            eprintln!("NapCat update check warning: {error}; using verified fallback metadata");
            fallback_release()
        }
    };
    if let Some((runtime, version)) = preferred.as_ref() {
        if compare_release_versions(version, &release.version)
            .is_some_and(|ordering| ordering != std::cmp::Ordering::Less)
        {
            return Ok((runtime.clone(), version.clone()));
        }
    }
    match prepare_release_runtime(data_dir, &release) {
        Ok(runtime) => Ok((runtime, release.version)),
        Err(update_error) => {
            if let Some((runtime, version)) = preferred {
                eprintln!("NapCat update warning: {update_error}; keeping {version}");
                return Ok((runtime, version));
            }
            if release.version != COMPONENT_VERSION {
                let fallback = fallback_release();
                return prepare_release_runtime(data_dir, &fallback)
                    .map(|runtime| (runtime, fallback.version));
            }
            Err(update_error)
        }
    }
}

#[cfg(target_os = "windows")]
fn prepare_release_runtime(data_dir: &Path, release: &NapcatRelease) -> Result<PathBuf, String> {
    let connector_dir = data_dir.join("qq-connector");
    let runtime = connector_dir.join("napcat").join(&release.version);
    if valid_runtime(&runtime) {
        return Ok(runtime);
    }
    fs::create_dir_all(&connector_dir).map_err(display)?;
    let cache_dir = data_dir.join("cache");
    fs::create_dir_all(&cache_dir).map_err(display)?;
    let archive = cache_dir.join(&release.archive_name);
    if archive.exists()
        && (verify_archive_size(&archive, release.archive_size).is_err()
            || verify_sha256(&archive)? != release.sha256)
    {
        fs::remove_file(&archive).map_err(display)?;
    }
    if !archive.exists() {
        let temporary = cache_dir.join(format!("{}.download", release.archive_name));
        if temporary.exists() {
            fs::remove_file(&temporary).map_err(display)?;
        }
        let status = Command::new("curl.exe")
            .args(archive_download_arguments(release))
            .arg(&temporary)
            .arg(&release.download_url)
            .status()
            .map_err(|error| format!("cannot run Windows curl to download NapCat: {error}"))?;
        if !status.success() {
            let _ = fs::remove_file(&temporary);
            return Err(
                "NapCat download failed; check the network and retry from the web page".into(),
            );
        }
        if let Err(error) = verify_archive_size(&temporary, release.archive_size) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        let digest = verify_sha256(&temporary)?;
        if digest != release.sha256 {
            let _ = fs::remove_file(&temporary);
            return Err(format!(
                "NapCat archive integrity check failed: expected {}, got {digest}",
                release.sha256
            ));
        }
        fs::rename(temporary, &archive).map_err(display)?;
    }

    let installing = connector_dir.join(format!("napcat-installing-{}", release.version));
    if installing.exists() {
        fs::remove_dir_all(&installing).map_err(display)?;
    }
    fs::create_dir_all(&installing).map_err(display)?;
    let extract_script = connector_dir.join("extract-napcat.ps1");
    fs::write(&extract_script, EXTRACT_SCRIPT).map_err(display)?;
    let status = Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&extract_script)
        .arg("-ArchivePath")
        .arg(&archive)
        .arg("-DestinationPath")
        .arg(&installing)
        .status();
    let _ = fs::remove_file(&extract_script);
    let status = status.map_err(|error| format!("cannot extract the NapCat archive: {error}"))?;
    if !status.success() || !valid_runtime(&installing) {
        let _ = fs::remove_dir_all(&installing);
        return Err(
            "the verified NapCat archive did not contain the required Windows runtime".into(),
        );
    }
    if let Some(parent) = runtime.parent() {
        fs::create_dir_all(parent).map_err(display)?;
    }
    quarantine_invalid_runtime(&runtime)?;
    fs::rename(&installing, &runtime).map_err(display)?;
    let notice = format!(
        "NapCat {}\r\nSource: https://github.com/NapNeko/NapCatQQ\r\nArchive: {}\r\nSHA-256: {}\r\nDownloaded directly at the user's request; not redistributed by Dice Keeper.\r\n",
        release.version, release.download_url, release.sha256
    );
    fs::write(connector_dir.join("NAPCAT-SOURCE.txt"), notice).map_err(display)?;
    Ok(runtime)
}

#[cfg(any(target_os = "windows", test))]
fn valid_runtime(path: &Path) -> bool {
    [
        "NapCatWinBootMain.exe",
        "NapCatWinBootHook.dll",
        "launcher-user.bat",
        "napcat.mjs",
        "qqnt.json",
    ]
    .iter()
    .all(|name| path.join(name).is_file())
}

#[cfg(any(target_os = "windows", test))]
fn quarantine_invalid_runtime(runtime: &Path) -> Result<Option<PathBuf>, String> {
    if !runtime.exists() || valid_runtime(runtime) {
        return Ok(None);
    }
    let parent = runtime
        .parent()
        .ok_or_else(|| "NapCat runtime has no parent directory".to_owned())?;
    let version = runtime
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "NapCat runtime has an invalid directory name".to_owned())?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let quarantine = parent.join(format!("napcat-invalid-{version}-{timestamp}"));
    fs::rename(runtime, &quarantine).map_err(|error| {
        format!(
            "cannot quarantine the invalid NapCat runtime {}: {error}",
            runtime.display()
        )
    })?;
    Ok(Some(quarantine))
}

#[cfg(target_os = "windows")]
fn verify_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(display)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(display)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn managed_onebot_config(web_port: u16, onebot_token: &str) -> Value {
    json!({
        "network":{
            "httpServers":[],
            "httpSseServers":[],
            "httpClients":[],
            "websocketServers":[],
            "websocketClients":[{
                "name":"dice-keeper-managed",
                "enable":true,
                "url":format!("ws://127.0.0.1:{web_port}/integrations/onebot/v11/ws?managed=1"),
                "messagePostFormat":"array",
                "reportSelfMessage":false,
                "reconnectInterval":5000,
                "token":onebot_token,
                "debug":false,
                "heartInterval":30000,
                "verifyCertificate":true
            }],
            "plugins":[]
        },
        "musicSignUrl":"",
        "enableLocalFile2Url":true,
        "parseMultMsg":false,
        "imageDownloadProxy":"",
        "timeout":{
            "baseTimeout":10000,
            "uploadSpeedKBps":256,
            "downloadSpeedKBps":256,
            "maxTimeout":1800000
        }
    })
}

fn write_runtime_config(
    runtime: &Path,
    web_port: u16,
    onebot_token: &str,
    enable_switch_control: bool,
) -> Result<(), String> {
    let config_dir = runtime.join("config");
    fs::create_dir_all(&config_dir).map_err(display)?;
    let onebot = serde_json::to_vec_pretty(&managed_onebot_config(web_port, onebot_token))
        .map_err(display)?;
    fs::write(config_dir.join("onebot11.json"), &onebot).map_err(display)?;
    for entry in fs::read_dir(&config_dir).map_err(display)? {
        let entry = entry.map_err(display)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("onebot11_") && name.ends_with(".json") {
            fs::write(entry.path(), &onebot).map_err(display)?;
        }
    }
    let mut webui = json!({
        "host":"127.0.0.1",
        "port":NAPCAT_WEBUI_PORT,
        "disableWebUI":!enable_switch_control,
        "autoLoginAccount":"",
    });
    if enable_switch_control {
        webui["token"] = Value::String(onebot_token.to_owned());
    }
    let webui = serde_json::to_vec_pretty(&webui).map_err(display)?;
    fs::write(config_dir.join("webui.json"), webui).map_err(display)?;
    Ok(())
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory(name: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("dice-personal-qq-{name}-{suffix}"));
        fs::create_dir_all(&path).expect("create temporary directory");
        path
    }

    fn write_request(directory: &Path, request: Value) {
        fs::write(
            directory.join(REQUEST_FILE),
            serde_json::to_vec(&request).expect("serialize request"),
        )
        .expect("write request");
    }

    #[test]
    fn request_action_defaults_legacy_requests_to_start() {
        let directory = temporary_directory("legacy-request");
        write_request(
            &directory,
            json!({"requested":true,"risk_acknowledged":true}),
        );

        assert_eq!(
            read_request_action(&directory).expect("read legacy request"),
            PersonalQqRequestAction::Start
        );
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn request_action_accepts_switch_and_rejects_unknown_actions() {
        let directory = temporary_directory("switch-request");
        write_request(
            &directory,
            json!({"requested":true,"risk_acknowledged":true,"action":"switch"}),
        );
        assert_eq!(
            read_request_action(&directory).expect("read switch request"),
            PersonalQqRequestAction::Switch
        );

        write_request(
            &directory,
            json!({"requested":true,"risk_acknowledged":true,"action":"replace"}),
        );
        assert!(read_request_action(&directory).is_err());

        write_request(
            &directory,
            json!({"requested":true,"risk_acknowledged":false,"action":"start"}),
        );
        assert!(read_request_action(&directory).is_err());
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn generated_config_exposes_only_the_reverse_websocket_client() {
        let config = managed_onebot_config(8088, "private-token");
        assert_eq!(config["network"]["httpServers"], json!([]));
        assert_eq!(config["network"]["websocketServers"], json!([]));
        assert_eq!(
            config["network"]["websocketClients"][0]["url"],
            "ws://127.0.0.1:8088/integrations/onebot/v11/ws?managed=1"
        );
        assert_eq!(
            config["network"]["websocketClients"][0]["token"],
            "private-token"
        );
        assert_eq!(
            config["network"]["websocketClients"][0]["reportSelfMessage"],
            false
        );
        assert_eq!(config["enableLocalFile2Url"], true);
    }

    #[test]
    fn runtime_config_disables_webui_and_updates_known_account_files() {
        let runtime = temporary_directory("runtime-config");
        fs::create_dir_all(runtime.join("config")).expect("create config directory");
        fs::write(runtime.join("config/onebot11_12345.json"), b"{}").expect("write account config");
        write_runtime_config(&runtime, 8091, "secret-value", false).expect("write runtime config");
        let account: Value = serde_json::from_slice(
            &fs::read(runtime.join("config/onebot11_12345.json")).expect("read account config"),
        )
        .expect("parse account config");
        let webui: Value = serde_json::from_slice(
            &fs::read(runtime.join("config/webui.json")).expect("read webui config"),
        )
        .expect("parse webui config");
        assert_eq!(
            account["network"]["websocketClients"][0]["url"],
            "ws://127.0.0.1:8091/integrations/onebot/v11/ws?managed=1"
        );
        assert_eq!(webui["disableWebUI"], true);
        assert_eq!(webui["autoLoginAccount"], "");
        assert!(!webui.to_string().contains("secret-value"));
        fs::remove_dir_all(runtime).expect("remove temporary directory");
    }

    #[test]
    fn switch_control_is_loopback_only_and_disabled_for_the_next_start() {
        let runtime = temporary_directory("switch-control");
        write_runtime_config(&runtime, 8091, "private-switch-token", true)
            .expect("write switch runtime config");
        let webui_path = runtime.join("config/webui.json");
        let webui: Value =
            serde_json::from_slice(&fs::read(&webui_path).expect("read switch WebUI config"))
                .expect("parse switch WebUI config");
        assert_eq!(webui["host"], "127.0.0.1");
        assert_eq!(webui["port"], NAPCAT_WEBUI_PORT);
        assert_eq!(webui["disableWebUI"], false);
        assert_eq!(webui["autoLoginAccount"], "");
        assert_eq!(webui["token"], "private-switch-token");

        disable_switch_webui(&runtime).expect("disable switch control");
        let disabled: Value =
            serde_json::from_slice(&fs::read(&webui_path).expect("read disabled WebUI config"))
                .expect("parse disabled WebUI config");
        assert_eq!(disabled["disableWebUI"], true);
        fs::remove_dir_all(runtime).expect("remove temporary directory");
    }

    #[test]
    fn account_switch_clears_only_login_selection_and_qrcode_state() {
        let data_dir = temporary_directory("account-switch");
        let runtime = data_dir.join("qq-connector/napcat/v4.18.13");
        fs::create_dir_all(runtime.join("config")).expect("create config directory");
        fs::create_dir_all(runtime.join("cache")).expect("create cache directory");
        fs::write(
            runtime.join("config/webui.json"),
            br#"{"autoLoginAccount":"123456","theme":{"name":"dark"}}"#,
        )
        .expect("write WebUI config");
        fs::write(
            runtime.join("config/.env"),
            "# keep this comment\r\nNAPCAT_QUICK_ACCOUNT=123456\r\nKEEP_SETTING=yes\r\nNAPCAT_QUICK_PASSWORD=secret\r\nNAPCAT_QUICK_PASSWORD_MD5=00000000000000000000000000000000\r\n",
        )
        .expect("write login environment");
        fs::write(runtime.join("cache/qrcode.png"), b"stale QR").expect("write runtime QR");
        fs::write(runtime.join("config/onebot11_123456.json"), b"keep")
            .expect("write unrelated NapCat config");
        fs::create_dir_all(control_dir(&data_dir)).expect("create control directory");
        fs::write(qrcode_path(&data_dir), b"published stale QR").expect("write published QR");
        fs::write(data_dir.join("postgres-data-marker"), b"keep database")
            .expect("write unrelated data marker");

        clear_account_selection(&data_dir, &runtime).expect("clear account selection");

        let webui: Value = serde_json::from_slice(
            &fs::read(runtime.join("config/webui.json")).expect("read WebUI config"),
        )
        .expect("parse WebUI config");
        assert_eq!(webui["autoLoginAccount"], "");
        assert_eq!(webui["theme"]["name"], "dark");
        let environment =
            fs::read_to_string(runtime.join("config/.env")).expect("read environment");
        assert!(environment.contains("# keep this comment"));
        assert!(environment.contains("KEEP_SETTING=yes"));
        assert!(!environment.contains("NAPCAT_QUICK_"));
        assert!(!runtime.join("cache/qrcode.png").exists());
        assert!(!qrcode_path(&data_dir).exists());
        assert_eq!(
            fs::read(runtime.join("config/onebot11_123456.json"))
                .expect("read unrelated NapCat config"),
            b"keep"
        );
        assert_eq!(
            fs::read(data_dir.join("postgres-data-marker")).expect("read unrelated data marker"),
            b"keep database"
        );
        fs::remove_dir_all(data_dir).expect("remove temporary directory");
    }

    #[test]
    fn status_file_contains_no_connector_secret() {
        let directory = temporary_directory("status");
        write_component_version(&directory, "v4.19.2").expect("write component version");
        write_status(&directory, "running", "ready").expect("write status");
        let status: Value =
            serde_json::from_slice(&fs::read(directory.join(STATUS_FILE)).expect("read status"))
                .expect("parse status");
        assert_eq!(status["state"], "running");
        assert_eq!(status["component_version"], "v4.19.2");
        assert!(!status.to_string().contains("token"));
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn stable_release_metadata_requires_the_official_archive_and_digest() {
        let release = json!({
            "tag_name":"v4.19.2",
            "draft":false,
            "prerelease":false,
            "assets":[{
                "name":"NapCat.Shell.zip",
                "state":"uploaded",
                "size":30_000_000,
                "digest":format!("sha256:{}", "a".repeat(64)),
                "browser_download_url":"https://github.com/NapNeko/NapCatQQ/releases/download/v4.19.2/NapCat.Shell.zip"
            }]
        });
        let parsed = parse_release_metadata(&release).expect("parse stable release");
        assert_eq!(parsed.version, "v4.19.2");
        assert_eq!(parsed.archive_name, "NapCat.Shell-v4.19.2.zip");
        assert_eq!(parsed.sha256, "a".repeat(64));
        assert_eq!(parsed.archive_size, 30_000_000);

        let mut wrong_url = release.clone();
        wrong_url["assets"][0]["browser_download_url"] =
            json!("https://example.com/NapCat.Shell.zip");
        assert!(parse_release_metadata(&wrong_url).is_err());

        let mut prerelease = release;
        prerelease["prerelease"] = json!(true);
        assert!(parse_release_metadata(&prerelease).is_err());
    }

    #[test]
    fn fallback_release_has_a_pinned_archive_size() {
        let fallback = fallback_release();
        assert_eq!(fallback.archive_size, 29_430_771);
        assert_eq!(fallback.sha256, FALLBACK_ARCHIVE_SHA256);
    }

    #[test]
    fn archive_download_is_bounded_and_uses_the_release_size() {
        let release = fallback_release();
        let arguments = archive_download_arguments(&release);
        let joined = arguments.join(" ");

        assert!(joined.contains("--connect-timeout 10"));
        assert!(joined.contains("--max-time 180"));
        assert!(joined.contains("--retry 2"));
        assert!(joined.contains("--retry-delay 1"));
        assert!(joined.contains("--max-filesize 29430771"));
    }

    #[test]
    fn archive_size_must_match_the_release_exactly() {
        let directory = temporary_directory("archive-size");
        let archive = directory.join("NapCat.Shell.zip");
        fs::write(&archive, b"1234").expect("write archive fixture");

        verify_archive_size(&archive, 4).expect("accept exact archive size");
        assert!(verify_archive_size(&archive, 3).is_err());
        assert!(verify_archive_size(&archive, 5).is_err());

        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn corrupt_installed_runtime_is_quarantined_without_touching_its_contents() {
        let directory = temporary_directory("runtime-quarantine");
        let runtime = directory.join("napcat").join("v4.19.2");
        fs::create_dir_all(&runtime).expect("create invalid runtime");
        fs::write(
            runtime.join("partial-download.txt"),
            b"preserve for diagnosis",
        )
        .expect("write invalid runtime marker");

        let quarantine = quarantine_invalid_runtime(&runtime)
            .expect("quarantine invalid runtime")
            .expect("invalid runtime needs quarantine");

        assert!(!runtime.exists());
        assert!(quarantine
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("napcat-invalid-v4.19.2-")));
        assert_eq!(
            fs::read(quarantine.join("partial-download.txt")).expect("read quarantined marker"),
            b"preserve for diagnosis"
        );

        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn release_versions_are_compared_numerically_without_downgrades() {
        assert_eq!(
            compare_release_versions("v4.19.0", "v4.18.13"),
            Some(std::cmp::Ordering::Greater)
        );
        assert_eq!(
            compare_release_versions("v4.18.13", "v4.18.13"),
            Some(std::cmp::Ordering::Equal)
        );
        assert_eq!(compare_release_versions("latest", "v4.18.13"), None);
    }

    #[test]
    fn missing_qq_status_is_stable_and_does_not_expose_a_path() {
        let directory = temporary_directory("missing-qq-status");
        write_missing_qq_status(&directory).expect("write missing QQ status");
        let status: Value = serde_json::from_slice(
            &fs::read(directory.join(STATUS_FILE)).expect("read missing QQ status"),
        )
        .expect("parse missing QQ status");

        assert_eq!(status["state"], "missing_qq");
        assert_eq!(status["message"], MISSING_QQ_MESSAGE);
        assert!(!status["message"]
            .as_str()
            .expect("status message")
            .contains("C:\\"));
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn registry_values_are_converted_to_qq_executable_candidates() {
        assert_eq!(
            registry_candidate(
                r#""C:\Program Files\Tencent\QQNT\QQ.exe",0"#,
                RegistryCandidateKind::Executable,
            ),
            Some(PathBuf::from(r"C:\Program Files\Tencent\QQNT\QQ.exe"))
        );
        assert_eq!(
            registry_candidate(
                r"C:\Program Files\Tencent\QQNT",
                RegistryCandidateKind::InstallDirectory,
            ),
            Some(PathBuf::from(r"C:\Program Files\Tencent\QQNT\QQ.exe"))
        );
        assert_eq!(
            registry_candidate(
                r#""C:\Program Files\Tencent\QQNT\QQUninstall.exe" /S"#,
                RegistryCandidateKind::UninstallCommand,
            ),
            Some(PathBuf::from(r"C:\Program Files\Tencent\QQNT\QQ.exe"))
        );
        assert_eq!(
            registry_candidate(
                r#""C:\Program Files\Tencent\QQNT\NotQQ.exe""#,
                RegistryCandidateKind::Executable,
            ),
            None
        );
    }

    #[test]
    fn expandable_registry_values_preserve_unknown_variables() {
        let expanded =
            expand_percent_variables(r"%ProgramFiles%\Tencent\%Unknown%\QQ.exe", |name| {
                (name == "ProgramFiles").then(|| r"C:\Apps".to_owned())
            });
        assert_eq!(expanded, r"C:\Apps\Tencent\%Unknown%\QQ.exe");
    }

    #[test]
    fn candidate_validation_requires_a_real_qq_executable_file() {
        let directory = temporary_directory("candidate-validation");
        let decoy = directory.join("NotQQ.exe");
        let qq = directory.join("QQ.exe");
        fs::write(&decoy, b"decoy").expect("write decoy executable");
        fs::write(&qq, b"qq").expect("write QQ executable");

        assert_eq!(
            first_existing_qq([directory.join("missing/QQ.exe"), decoy, qq.clone()]),
            Some(qq)
        );
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn common_install_roots_include_qqnt_and_per_user_locations() {
        let root = Path::new(r"C:\Apps");
        let mut candidates = Vec::new();
        append_program_files_candidates(&mut candidates, root);
        append_local_app_data_candidates(&mut candidates, root);

        assert!(candidates.contains(&root.join("Tencent").join("QQNT").join("QQ.exe")));
        assert!(candidates.contains(
            &root
                .join("Programs")
                .join("Tencent")
                .join("QQ")
                .join("QQ.exe")
        ));
    }

    #[test]
    fn extraction_script_uses_named_parameters_instead_of_command_args() {
        assert!(EXTRACT_SCRIPT.contains("[string]$ArchivePath"));
        assert!(EXTRACT_SCRIPT.contains("[string]$DestinationPath"));
        assert!(EXTRACT_SCRIPT.contains(
            "Expand-Archive -LiteralPath $ArchivePath -DestinationPath $DestinationPath -Force"
        ));
        assert!(!EXTRACT_SCRIPT.contains("$args"));
    }

    #[test]
    fn napcat_process_waits_for_job_assignment_gate() {
        assert!(NAPCAT_START_GATE_SCRIPT.contains("DICE_KEEPER_NAPCAT_START_GATE"));
        assert!(NAPCAT_START_GATE_SCRIPT.contains("DICE_KEEPER_NAPCAT_LAUNCHER"));
        assert!(NAPCAT_START_GATE_SCRIPT.contains("Start-Sleep"));
    }

    #[test]
    fn login_status_tells_users_where_the_qrcode_is() {
        assert!(LOGIN_REQUIRED_MESSAGE.contains("本网页"));
        assert!(LOGIN_REQUIRED_MESSAGE.contains("二维码"));
    }

    #[test]
    fn napcat_output_is_copied_to_both_log_and_console() {
        let mut input = "请扫描二维码\n".as_bytes();
        let mut log = Vec::new();
        let mut console = Vec::new();

        copy_napcat_output(&mut input, &mut log, &mut console).expect("relay output");

        assert_eq!(log, "请扫描二维码\n".as_bytes());
        assert_eq!(console, log);
    }

    #[test]
    fn napcat_output_keeps_draining_when_one_destination_fails() {
        struct FailingWriter;

        impl Write for FailingWriter {
            fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
            }
        }

        let expected = vec![b'x'; 24 * 1024];
        let mut input = expected.as_slice();
        let mut console = Vec::new();

        copy_napcat_output(&mut input, &mut FailingWriter, &mut console)
            .expect("drain NapCat output");

        assert_eq!(console, expected);
    }

    #[test]
    fn qrcode_is_only_ready_after_a_complete_png_is_written() {
        let directory = temporary_directory("qrcode-complete");
        let qrcode = directory.join("qrcode.png");
        let mut complete = PNG_SIGNATURE.to_vec();
        complete.extend_from_slice(b"login-qr-payload");
        complete.extend_from_slice(PNG_IEND);

        fs::write(&qrcode, &complete[..complete.len() - PNG_IEND.len()])
            .expect("write incomplete QR code");
        assert!(!complete_qrcode_png(&qrcode));

        fs::write(&qrcode, complete).expect("write complete QR code");
        assert!(complete_qrcode_png(&qrcode));

        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn complete_qrcode_is_published_to_the_stable_control_path() {
        let directory = temporary_directory("qrcode-publish");
        let source = directory.join("runtime/cache/qrcode.png");
        fs::create_dir_all(source.parent().unwrap()).expect("create QR cache");
        let mut complete = PNG_SIGNATURE.to_vec();
        complete.extend_from_slice(b"login-qr-payload");
        complete.extend_from_slice(PNG_IEND);
        fs::write(&source, &complete).expect("write source QR code");
        let target = qrcode_path(&directory);

        publish_qrcode(&source, &target).expect("publish QR code");

        assert_eq!(fs::read(target).expect("read published QR code"), complete);
        fs::remove_dir_all(directory).expect("remove temporary directory");
    }

    #[test]
    fn login_qrcode_uses_napcat_runtime_cache() {
        assert_eq!(
            login_qrcode_path(Path::new(r"C:\\DiceKeeper\\napcat")),
            Path::new(r"C:\\DiceKeeper\\napcat")
                .join("cache")
                .join("qrcode.png")
        );
    }

    #[test]
    fn portable_qrcode_path_is_stable_across_component_updates() {
        assert_eq!(
            qrcode_path(Path::new(r"C:\\DiceKeeper\\data")),
            Path::new(r"C:\\DiceKeeper\\data")
                .join("control")
                .join("personal-qq.qrcode.png")
        );
    }
}
